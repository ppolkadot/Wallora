use std::sync::{Arc, Mutex};

use raw_window_handle::HasWindowHandle;

#[derive(Clone, Copy)]
struct ZoomBounds {
    rect: [f32; 4],
    ui_scale: f32,
}

#[cfg(any(target_os = "windows", test))]
impl ZoomBounds {
    fn contains(self, (client_x, client_y): (i32, i32), dpi: u32) -> bool {
        let scale = self.ui_scale * dpi as f32 / 96.0;
        let [left, top, width, height] = self.rect;
        scale > 0.0
            && scale.is_finite()
            && (left * scale..(left + width) * scale).contains(&(client_x as f32))
            && (top * scale..(top + height) * scale).contains(&(client_y as f32))
    }
}

/// Shares the caption button's last laid-out client rectangle with the window thread.
#[derive(Clone, Default)]
pub struct SnapLayout {
    bounds: Arc<Mutex<Option<ZoomBounds>>>,
}

impl SnapLayout {
    /// Coordinates are in app layout units, before app zoom and monitor DPI.
    pub fn set_zoom_bounds(&self, rect: [f32; 4], ui_scale: f32) {
        if let Ok(mut bounds) = self.bounds.lock() {
            *bounds = Some(ZoomBounds { rect, ui_scale });
        }
    }

    pub fn clear(&self) {
        if let Ok(mut bounds) = self.bounds.lock() {
            *bounds = None;
        }
    }

    /// Installs the non-client hit test on the HWND's owning thread.
    pub fn attach(&self, window: &(impl HasWindowHandle + ?Sized)) {
        #[cfg(target_os = "windows")]
        native::attach(self, window);
        #[cfg(not(target_os = "windows"))]
        let _ = window;
    }
}

#[cfg(target_os = "windows")]
mod native {
    use super::*;
    use raw_window_handle::RawWindowHandle;
    use std::cell::Cell;
    use std::rc::Rc;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Controls::WM_MOUSELEAVE;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
    };
    use windows::Win32::UI::Shell::{
        DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetWindowThreadProcessId, HTCLIENT, HTMAXBUTTON, WM_CAPTURECHANGED,
        WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK,
        WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE,
    };

    const SUBCLASS_ID: usize = 1;
    fn leave_zoom(over_zoom: &Cell<bool>, captured: bool) -> bool {
        // Client capture can generate an NC leave even while the pointer remains over the light.
        // Keep suppressing client leaves until movement or release supplies the real position.
        !captured && over_zoom.replace(false)
    }

    struct CaptionState {
        layout: SnapLayout,
        over_zoom: Cell<bool>,
        releasing: Cell<bool>,
        destroyed: Cell<bool>,
    }

    pub(super) fn attach(layout: &SnapLayout, window: &(impl HasWindowHandle + ?Sized)) {
        let Ok(handle) = window.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(win32) = handle.as_raw() else {
            return;
        };
        let hwnd = HWND(win32.hwnd.get() as *mut _);
        // SAFETY: `window::run` calls us on the thread that owns this live HWND. The installed
        // subclass owns one reference until WM_NCDESTROY. Failed installs drop it here.
        unsafe {
            if GetWindowThreadProcessId(hwnd, None) != GetCurrentThreadId() {
                tracing::warn!("Snap Layout caption must be installed on the window thread");
                return;
            }
            if GetWindowSubclass(hwnd, Some(caption_proc), SUBCLASS_ID, None).as_bool() {
                return;
            }
            let data = Rc::into_raw(Rc::new(CaptionState {
                layout: layout.clone(),
                over_zoom: Cell::new(false),
                releasing: Cell::new(false),
                destroyed: Cell::new(false),
            }));
            if !SetWindowSubclass(hwnd, Some(caption_proc), SUBCLASS_ID, data as usize).as_bool() {
                drop(Rc::from_raw(data));
                tracing::warn!("could not install the Snap Layout caption hit test");
            }
        }
    }

    fn lparam_point(coords: LPARAM) -> POINT {
        // The words are signed because monitors or dragged pointers can sit left/above origin.
        POINT {
            x: coords.0 as i16 as i32,
            y: (coords.0 >> 16) as i16 as i32,
        }
    }

    fn client_point(hwnd: HWND, coords: LPARAM) -> Option<POINT> {
        let mut point = lparam_point(coords);
        // SAFETY: Called from the subclass of a live HWND, with a valid writable point.
        unsafe { ScreenToClient(hwnd, &mut point) }
            .as_bool()
            .then_some(point)
    }

    fn is_over_zoom(hwnd: HWND, state: &CaptionState, point: POINT) -> bool {
        // SAFETY: `hwnd` is the live HWND currently running `caption_proc`.
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        state
            .layout
            .bounds
            .lock()
            .ok()
            .and_then(|bounds| *bounds)
            .is_some_and(|bounds| bounds.contains((point.x, point.y), dpi))
    }

    fn track_leave(hwnd: HWND, non_client: bool) {
        // SAFETY: Called on the HWND's owning thread from its installed subclass.
        let _ = unsafe {
            TrackMouseEvent(&mut TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: if non_client {
                    TME_LEAVE | TME_NONCLIENT
                } else {
                    TME_LEAVE
                },
                hwndTrack: hwnd,
                dwHoverTime: 0,
            })
        };
    }

    unsafe fn forward_release(
        hwnd: HWND,
        wparam: WPARAM,
        lparam: LPARAM,
        state: &CaptionState,
    ) -> LRESULT {
        state.releasing.set(true);
        // SAFETY: Called only from the active subclass callback for this HWND.
        let result = unsafe { DefSubclassProc(hwnd, WM_LBUTTONUP, wparam, lparam) };
        state.releasing.set(false);
        if !state.destroyed.get() {
            let over = is_over_zoom(hwnd, state, lparam_point(lparam));
            state.over_zoom.set(over);
            track_leave(hwnd, over);
        }
        result
    }

    #[allow(unsafe_op_in_unsafe_fn)]
    unsafe extern "system" fn caption_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        subclass_id: usize,
        data: usize,
    ) -> LRESULT {
        // Forwarding can synchronously reenter this procedure, including for destruction.
        // Keep our own reference while the next procedure is running.
        let data = data as *const CaptionState;
        if message == WM_NCDESTROY {
            let state = Rc::from_raw(data);
            state.destroyed.set(true);
            let _ = RemoveWindowSubclass(hwnd, Some(caption_proc), subclass_id);
            return DefSubclassProc(hwnd, message, wparam, lparam);
        }
        Rc::increment_strong_count(data);
        let state = Rc::from_raw(data);
        match message {
            WM_NCHITTEST => {
                let over_zoom = client_point(hwnd, lparam)
                    .is_some_and(|point| is_over_zoom(hwnd, &state, point));
                let hit = DefSubclassProc(hwnd, message, wparam, lparam);
                // Preserve any native resize edge or other non-client result.
                return if over_zoom && hit.0 == HTCLIENT as isize {
                    LRESULT(HTMAXBUTTON as isize)
                } else {
                    hit
                };
            }
            WM_NCMOUSEMOVE | WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK | WM_NCLBUTTONUP
                if wparam.0 == HTMAXBUTTON as usize =>
            {
                if let Some(point) = client_point(hwnd, lparam) {
                    let coords =
                        LPARAM((point.x as u16 as u32 | (point.y as u16 as u32) << 16) as isize);
                    state.over_zoom.set(true);
                    // Keep the existing Iced hover, focus, press and release path. Winit captures
                    // on client button-down, so the normal button-up usually arrives as client.
                    DefSubclassProc(hwnd, WM_MOUSEMOVE, WPARAM(0), coords);
                    if state.destroyed.get() {
                        return LRESULT(0);
                    }
                    if message == WM_NCMOUSEMOVE {
                        track_leave(hwnd, true);
                        // The NC move also reaches Windows so it can show the Snap Layout menu.
                    } else {
                        return if message == WM_NCLBUTTONUP {
                            forward_release(hwnd, WPARAM(0), coords, &state)
                        } else {
                            DefSubclassProc(hwnd, WM_LBUTTONDOWN, WPARAM(0), coords)
                        };
                    }
                }
            }
            WM_MOUSELEAVE if state.over_zoom.get() => {
                // Moving from client content into the green button (or synthesizing WM_MOUSEMOVE
                // over the NC button) generates a client leave. The non-client tracker takes over
                // while the pointer stays on the button.
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                let point = lparam_point(lparam);
                if GetCapture() == hwnd {
                    let over = is_over_zoom(hwnd, &state, point);
                    if state.over_zoom.replace(over) && !over {
                        track_leave(hwnd, false);
                    }
                } else if state.over_zoom.replace(false) {
                    track_leave(hwnd, false);
                }
            }
            WM_LBUTTONUP if state.over_zoom.get() => {
                return forward_release(hwnd, wparam, lparam, &state);
            }
            WM_CAPTURECHANGED => {
                let res = DefSubclassProc(hwnd, message, wparam, lparam);
                if !state.destroyed.get()
                    && !state.releasing.get()
                    && GetCapture() != hwnd
                    && state.over_zoom.get()
                {
                    let mut point = POINT::default();
                    let over = GetCursorPos(&mut point).is_ok()
                        && ScreenToClient(hwnd, &mut point).as_bool()
                        && is_over_zoom(hwnd, &state, point);
                    if over {
                        track_leave(hwnd, true);
                    } else {
                        state.over_zoom.set(false);
                        DefSubclassProc(hwnd, WM_MOUSELEAVE, WPARAM(0), LPARAM(0));
                    }
                }
                return res;
            }
            WM_NCMOUSELEAVE | WM_NCMOUSEMOVE
                if leave_zoom(
                    &state.over_zoom,
                    state.releasing.get() || GetCapture() == hwnd,
                ) =>
            {
                DefSubclassProc(hwnd, WM_MOUSELEAVE, WPARAM(0), LPARAM(0));
                if state.destroyed.get() {
                    return LRESULT(0);
                }
            }
            _ => {}
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }

    #[test]
    fn non_client_leave_preserves_zoom_hover_during_client_capture() {
        let over_zoom = Cell::new(true);
        assert!(!leave_zoom(&over_zoom, true));
        assert!(
            over_zoom.get(),
            "a queued client leave must still be suppressed"
        );
        assert!(leave_zoom(&over_zoom, false));
        assert!(!over_zoom.get());
        assert!(!leave_zoom(&over_zoom, false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_hit_test_uses_client_coordinates_app_zoom_and_monitor_dpi() {
        let bounds = ZoomBounds {
            rect: [60.0, 8.0, 23.0, 28.0],
            ui_scale: 1.25,
        };
        // At 120 DPI the app's 125% zoom yields device scale 1.5625.
        assert!(bounds.contains((94, 13), 120));
        assert!(bounds.contains((129, 56), 120));
        assert!(!bounds.contains((93, 13), 120));
        assert!(!bounds.contains((130, 56), 120));
        assert!(!bounds.contains((94, 57), 120));
        assert!(!bounds.contains((-1, 13), 120));
        assert!(bounds.contains((150, 20), 192));
        assert!(!bounds.contains((150, 20), 96));
        assert!(!bounds.contains((0, 0), 0));
    }
}
