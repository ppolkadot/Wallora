//! Windows-specific platform integrations for Wallora.

pub mod credentials;
pub mod file_publish;
mod snap_layout;

pub use credentials::{DEFAULT_SERVICE_NAME, WindowsCredentialStore};
pub use file_publish::WindowsFilePublisher;
pub use snap_layout::SnapLayout;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use url::Url;
use wallora_core::domain::BackdropMode;
#[cfg(target_os = "windows")]
use windows::Win32::Foundation::{ERROR_SUCCESS, FILETIME, HWND, POINT, RECT};
#[cfg(target_os = "windows")]
use windows::Win32::Graphics::Dwm::{
    DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
#[cfg(target_os = "windows")]
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
#[cfg(target_os = "windows")]
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
#[cfg(target_os = "windows")]
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
#[cfg(target_os = "windows")]
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
#[cfg(target_os = "windows")]
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW, HIGHCONTRASTW_FLAGS};
#[cfg(target_os = "windows")]
use windows::Win32::UI::Controls::MARGINS;
#[cfg(target_os = "windows")]
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI,
};
#[cfg(target_os = "windows")]
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL};
#[cfg(target_os = "windows")]
use windows::Win32::UI::Shell::ShellExecuteW;
#[cfg(target_os = "windows")]
use windows::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_OK, MessageBoxW, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST,
    SPI_GETWORKAREA, SW_SHOWNORMAL, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW,
};
#[cfg(target_os = "windows")]
use windows::core::{PCWSTR, PWSTR, w};

/// Validates that an external hand-off URL points strictly to `https://wallhaven.cc/...` with
/// no embedded credentials.
pub fn validate_wallhaven_handoff_url(raw: &str) -> Result<Url, String> {
    let parsed = Url::parse(raw).map_err(|_| "invalid external URL".to_string())?;
    if !parsed.scheme().eq_ignore_ascii_case("https") {
        return Err("external hand-off URL must use HTTPS".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("external hand-off URL must not contain credentials".to_string());
    }
    let host_ok = parsed
        .host_str()
        .is_some_and(|h| h.eq_ignore_ascii_case("wallhaven.cc"));
    if !host_ok {
        return Err("external hand-off URL must point to wallhaven.cc".to_string());
    }
    Ok(parsed)
}

/// Opens a validated `https://wallhaven.cc/...` page in the user's default Windows browser.
pub fn open_wallhaven_in_browser(raw_url: &str) -> Result<(), String> {
    let parsed = validate_wallhaven_handoff_url(raw_url)?;
    #[cfg(target_os = "windows")]
    {
        let verb_wide: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
        let url_wide: Vec<u16> = parsed
            .as_str()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: Both buffers are valid, null-terminated UTF-16 slices alive for the call.
        let result = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(verb_wide.as_ptr()),
                PCWSTR(url_wide.as_ptr()),
                None,
                None,
                SW_SHOWNORMAL,
            )
        };
        if (result.0 as isize) > 32 {
            Ok(())
        } else {
            Err("Windows could not launch the default browser".to_string())
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = parsed;
        Err("external browser hand-off is only supported on Windows".to_string())
    }
}

/// Shows a native Windows error dialog box. Used by the application panic hook.
pub fn show_error_dialog(title: &str, message: &str) {
    #[cfg(target_os = "windows")]
    {
        let title_wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let message_wide: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: Both buffers are valid, null-terminated UTF-16 slices alive for the call.
        unsafe {
            let _ = MessageBoxW(
                None,
                PCWSTR(message_wide.as_ptr()),
                PCWSTR(title_wide.as_ptr()),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (title, message);
    }
}

/// Returns the current process working set (RSS) in bytes on Windows.
pub fn current_process_rss_bytes() -> Option<u64> {
    #[cfg(target_os = "windows")]
    {
        let mut counters = PROCESS_MEMORY_COUNTERS::default();
        let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        // SAFETY: `GetCurrentProcess()` returns a pseudo-handle; `counters` is properly sized.
        let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) };
        if ok.is_ok() {
            Some(counters.WorkingSetSize as u64)
        } else {
            None
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Returns cumulative kernel + user CPU time of the current process in milliseconds.
pub fn current_process_cpu_time_ms() -> Option<u64> {
    #[cfg(target_os = "windows")]
    {
        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        // SAFETY: `GetCurrentProcess()` returns a pseudo-handle and all FILETIME pointers are valid.
        let ok = unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        };
        if ok.is_ok() {
            let to_100ns =
                |ft: FILETIME| ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
            let total_100ns = to_100ns(kernel).saturating_add(to_100ns(user));
            Some(total_100ns / 10_000)
        } else {
            None
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Clamped startup and minimum window sizes in logical DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowBounds {
    pub initial: (f32, f32),
    pub minimum: (f32, f32),
}

/// Primary work-area origin and available client size in OS DIPs before application UI scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrimaryWorkArea {
    origin: (f32, f32),
    pub client_size: (f32, f32),
}

impl PrimaryWorkArea {
    /// Centers the outer window within the usable work area. `client_size` is already in OS DIPs.
    pub fn centered_position(self, client_size: (f32, f32)) -> (f32, f32) {
        (
            self.origin.0 + (self.client_size.0 - client_size.0).max(0.0) / 2.0,
            self.origin.1 + (self.client_size.1 - client_size.1).max(0.0) / 2.0,
        )
    }
}

/// Returns the origin and usable client size of the primary work area in OS DIPs.
///
/// `decorated` subtracts the standard caption and frame; a frameless window keeps the whole work
/// area. The DPI comes from the primary monitor's live effective DPI, falling back to the system
/// DPI when the monitor query fails.
pub fn primary_work_area(decorated: bool) -> Option<PrimaryWorkArea> {
    #[cfg(target_os = "windows")]
    {
        let mut rect = RECT::default();
        // SAFETY: `rect` is a stack-allocated `RECT` whose pointer matches `SPI_GETWORKAREA`.
        unsafe {
            SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some((&mut rect as *mut RECT).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .ok()?;
        let dpi = primary_monitor_dpi();
        let mut frame = RECT::default();
        if decorated {
            // SAFETY: The API adjusts a valid mutable RECT for a decorated window without a menu.
            unsafe {
                AdjustWindowRectExForDpi(
                    &mut frame,
                    WS_OVERLAPPEDWINDOW,
                    false,
                    WINDOW_EX_STYLE(0),
                    dpi,
                )
            }
            .ok()?;
        }
        let client_size = client_work_area_dips(
            (rect.right - rect.left, rect.bottom - rect.top),
            (frame.right - frame.left, frame.bottom - frame.top),
            dpi,
        )?;
        let scale = dpi as f32 / 96.0;
        Some(PrimaryWorkArea {
            origin: (rect.left as f32 / scale, rect.top as f32 / scale),
            client_size,
        })
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = decorated;
        None
    }
}

/// Effective DPI of the primary monitor, or the system DPI when it cannot be read.
#[cfg(target_os = "windows")]
fn primary_monitor_dpi() -> u32 {
    // SAFETY: `MonitorFromPoint` with `MONITOR_DEFAULTTOPRIMARY` always returns a valid handle.
    let monitor = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    let (mut dpi_x, mut dpi_y) = (0u32, 0u32);
    // SAFETY: both out-pointers reference live stack `u32`s.
    let ok = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    if ok.is_ok() && dpi_x > 0 {
        dpi_x
    } else {
        // SAFETY: This queries the process system DPI without modifying the thread context.
        unsafe { GetDpiForSystem() }
    }
}

#[cfg(any(target_os = "windows", test))]
fn client_work_area_dips(
    work_area_pixels: (i32, i32),
    frame_pixels: (i32, i32),
    dpi: u32,
) -> Option<(f32, f32)> {
    let width = work_area_pixels.0 - frame_pixels.0;
    let height = work_area_pixels.1 - frame_pixels.1;
    if dpi == 0 || width <= 0 || height <= 0 {
        return None;
    }
    let scale = dpi as f32 / 96.0;
    Some((
        (width as f32 / scale).floor(),
        (height as f32 / scale).floor(),
    ))
}

/// Reports whether the Control key is down as of the message currently being handled on the
/// calling (UI) thread. `None` when the platform cannot tell.
///
/// Window events carry modifier state that can go stale (a release delivered while another window
/// had focus, injected input). The OS answer lets a widget that latches Control drop a stuck flag
/// instead of treating every later wheel notch as a zoom.
pub fn control_key_down() -> Option<bool> {
    #[cfg(target_os = "windows")]
    {
        // SAFETY: `GetKeyState` only reads the calling thread's keyboard state table.
        let state = unsafe { GetKeyState(i32::from(VK_CONTROL.0)) };
        Some(state < 0)
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Queries Windows client-area animation preference (`SPI_GETCLIENTAREAANIMATION`).
/// Returns `true` when Windows animations are disabled by the user.
pub fn system_prefers_reduced_motion() -> bool {
    #[cfg(target_os = "windows")]
    {
        let mut animations_enabled: i32 = 1;
        // SAFETY: `animations_enabled` is a valid stack-allocated 4-byte Win32 `BOOL` buffer.
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&mut animations_enabled as *mut i32).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        ok.is_ok() && animations_enabled == 0
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Interprets the `EnableTransparency` personalization value. Missing means enabled, which is the
/// Windows default.
fn transparency_from_registry(value: Option<u32>) -> bool {
    value.is_none_or(|v| v != 0)
}

/// Reports the Windows "Transparency effects" personalization switch (`EnableTransparency`).
/// `true` when it is on or cannot be read.
pub fn system_transparency_enabled() -> bool {
    #[cfg(target_os = "windows")]
    {
        let mut data: u32 = 1;
        let mut size = std::mem::size_of::<u32>() as u32;
        // SAFETY: `data` and `size` are valid stack buffers for a `REG_DWORD` read and the key and
        // value names are static NUL terminated wide strings.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                w!("EnableTransparency"),
                RRF_RT_REG_DWORD,
                None,
                Some((&mut data as *mut u32).cast()),
                Some(&mut size),
            )
        };
        transparency_from_registry((status == ERROR_SUCCESS).then_some(data))
    }
    #[cfg(not(target_os = "windows"))]
    {
        true
    }
}

/// Reports whether a Windows high contrast theme is active (`SPI_GETHIGHCONTRAST`).
pub fn system_high_contrast() -> bool {
    #[cfg(target_os = "windows")]
    {
        let mut info = HIGHCONTRASTW {
            cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
            dwFlags: HIGHCONTRASTW_FLAGS(0),
            lpszDefaultScheme: PWSTR::null(),
        };
        // SAFETY: `info` is a stack `HIGHCONTRASTW` whose `cbSize` matches the buffer size passed.
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                info.cbSize,
                Some((&mut info as *mut HIGHCONTRASTW).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        ok.is_ok() && (info.dwFlags.0 & HCF_HIGHCONTRASTON.0) != 0
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Applies dark titlebar / rounded corners and optional Windows 11 DWM Acrylic or Mica backdrop.
///
/// Returns `true` when translucent system backdrop (`Acrylic` or `Mica`) was successfully applied
/// so the caller can paint translucent glass surfaces; returns `false` for `BackdropMode::Solid`
/// or on OS builds where DWM system backdrops are unavailable. A `true` result only says DWM
/// accepted the backdrop: the caller must still check that the wgpu surface is translucent.
pub fn apply_window_vibrancy<W: HasWindowHandle + ?Sized>(window: &W, mode: BackdropMode) -> bool {
    #[cfg(target_os = "windows")]
    {
        let Ok(handle) = window.window_handle() else {
            return false;
        };
        let RawWindowHandle::Win32(win32) = handle.as_raw() else {
            return false;
        };
        let hwnd = HWND(win32.hwnd.get() as *mut core::ffi::c_void);

        // Wallora uses a dark palette in both Windows themes. Request immersive dark chrome;
        // Windows still controls the backdrop pixels, so text contrast cannot assume a dark tint.
        let dark_mode: i32 = 1;
        // SAFETY: `hwnd` is an active Win32 window handle from `HasWindowHandle` and `dark_mode`
        // matches `DWMWA_USE_IMMERSIVE_DARK_MODE`'s 4-byte `BOOL` payload.
        if let Err(error) = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const dark_mode).cast(),
                std::mem::size_of::<i32>() as u32,
            )
        } {
            tracing::warn!(%error, "dwm immersive dark mode was rejected");
        }

        let corners = DWMWCP_ROUND;
        // SAFETY: `corners` matches `DWMWA_WINDOW_CORNER_PREFERENCE`'s 4-byte enum payload.
        if let Err(error) = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const corners).cast(),
                std::mem::size_of_val(&corners) as u32,
            )
        } {
            tracing::warn!(%error, "dwm rounded corners were rejected");
        }

        if mode == BackdropMode::Solid {
            // Undo a previous full-client extension when returning to a normal Windows frame.
            let margins = MARGINS::default();
            // SAFETY: live HWND from HasWindowHandle and valid zeroed MARGINS.
            let _ = unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) };
            let none = DWMSBT_NONE;
            // SAFETY: `none` matches `DWMWA_SYSTEMBACKDROP_TYPE`'s 4-byte enum payload.
            let cleared = unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    (&raw const none).cast(),
                    std::mem::size_of_val(&none) as u32,
                )
            };
            tracing::info!(
                ?mode,
                cleared = cleared.is_ok(),
                "dwm backdrop cleared, using in-app surfaces"
            );
            return false;
        }

        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        // SAFETY: `margins` is a valid stack-allocated `MARGINS` struct for `DwmExtendFrameIntoClientArea`.
        let extended = match unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) } {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(%error, "dwm could not extend the frame into the client area");
                false
            }
        };
        let backdrop = match mode {
            BackdropMode::Acrylic => DWMSBT_TRANSIENTWINDOW,
            BackdropMode::Mica => DWMSBT_MAINWINDOW,
            BackdropMode::Solid => DWMSBT_NONE,
        };
        // SAFETY: `backdrop` matches `DWMWA_SYSTEMBACKDROP_TYPE`'s 4-byte enum payload.
        let applied = match unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                (&raw const backdrop).cast(),
                std::mem::size_of_val(&backdrop) as u32,
            )
        } {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(%error, "dwm system backdrop was rejected");
                false
            }
        };
        tracing::info!(?mode, extended, applied, "dwm backdrop");
        extended && applied
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, mode);
        false
    }
}

/// Reads only this window's DWM attributes. Never enumerates windows, reads pixels or captures the desktop.
#[cfg(target_os = "windows")]
pub fn window_material_readback<W: HasWindowHandle + ?Sized>(
    window: &W,
) -> Option<(bool, Option<i32>, Option<i32>, bool)> {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DwmIsCompositionEnabled};
    use windows::Win32::UI::WindowsAndMessaging::IsZoomed;
    let handle = window.window_handle().ok()?;
    let RawWindowHandle::Win32(native) = handle.as_raw() else {
        return None;
    };
    let hwnd = HWND(native.hwnd.get() as *mut core::ffi::c_void);
    let read = |attribute| {
        let mut value = 0_i32;
        // SAFETY: both requested DWM attributes have a four-byte enum payload.
        unsafe {
            DwmGetWindowAttribute(
                hwnd,
                attribute,
                (&raw mut value).cast(),
                std::mem::size_of_val(&value) as u32,
            )
        }
        .ok()
        .map(|()| value)
    };
    // SAFETY: DWM supplies the BOOL value, and hwnd is live throughout the callback.
    let enabled = unsafe { DwmIsCompositionEnabled() }.ok()?.as_bool();
    // SAFETY: observing only the zoom state of our live window.
    let maximized = unsafe { IsZoomed(hwnd) }.as_bool();
    Some((
        enabled,
        read(DWMWA_SYSTEMBACKDROP_TYPE),
        read(DWMWA_WINDOW_CORNER_PREFERENCE),
        maximized,
    ))
}

/// Clamps preferred startup and minimum window dimensions so compact client work areas remain usable.
pub fn clamp_window_bounds(
    preferred: (f32, f32),
    minimum: (f32, f32),
    work_area: Option<(f32, f32)>,
) -> WindowBounds {
    match work_area {
        Some((wa_w, wa_h)) if wa_w > 0.0 && wa_h > 0.0 => {
            let min_w = minimum.0.min(wa_w);
            let min_h = minimum.1.min(wa_h);
            let init_w = preferred.0.min(wa_w).max(min_w);
            let init_h = preferred.1.min(wa_h).max(min_h);
            WindowBounds {
                initial: (init_w, init_h),
                minimum: (min_w, min_h),
            }
        }
        _ => WindowBounds {
            initial: preferred,
            minimum,
        },
    }
}

/// Converts a work area in OS DIPs into the logical space Iced lays out in under an application
/// UI scale, rounding down so `logical * ui_scale` never exceeds the work area.
pub fn work_area_in_ui_scale(work_area: Option<(f32, f32)>, ui_scale: f32) -> Option<(f32, f32)> {
    let scale = if ui_scale.is_finite() && ui_scale > 0.0 {
        ui_scale
    } else {
        1.0
    };
    work_area.map(|(w, h)| ((w / scale).floor(), (h / scale).floor()))
}

/// Startup bounds under an application UI scale.
///
/// Iced creates the OS window at `Settings::size * ui_scale` DIPs but forwards `min_size`
/// unscaled, so `initial` and `minimum` here are logical (pre-scale) sizes and `minimum_os` is
/// the matching OS-DIP minimum to hand to the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScaledWindowBounds {
    pub initial: (f32, f32),
    pub minimum: (f32, f32),
    pub minimum_os: (f32, f32),
}

pub fn clamp_window_bounds_for_scale(
    preferred: (f32, f32),
    minimum: (f32, f32),
    work_area_dips: Option<(f32, f32)>,
    ui_scale: f32,
) -> ScaledWindowBounds {
    let scale = if ui_scale.is_finite() && ui_scale > 0.0 {
        ui_scale
    } else {
        1.0
    };
    let bounds = clamp_window_bounds(
        preferred,
        minimum,
        work_area_in_ui_scale(work_area_dips, scale),
    );
    ScaledWindowBounds {
        initial: bounds.initial,
        minimum: bounds.minimum,
        // Winit rounds after converting logical DIPs to physical pixels.
        minimum_os: (bounds.minimum.0 * scale, bounds.minimum.1 * scale),
    }
}

#[cfg(test)]
mod tests {
    use super::{clamp_window_bounds, transparency_from_registry, validate_wallhaven_handoff_url};

    #[test]
    fn transparency_defaults_on_and_follows_the_dword() {
        assert!(transparency_from_registry(None));
        assert!(transparency_from_registry(Some(1)));
        assert!(!transparency_from_registry(Some(0)));
    }

    #[test]
    fn handoff_url_validation_allows_only_https_wallhaven() {
        assert!(validate_wallhaven_handoff_url("https://wallhaven.cc/settings").is_ok());
        assert!(validate_wallhaven_handoff_url("http://wallhaven.cc/settings").is_err());
        assert!(validate_wallhaven_handoff_url("https://evil.example/settings").is_err());
        assert!(validate_wallhaven_handoff_url("https://user:pass@wallhaven.cc/settings").is_err());
        assert!(validate_wallhaven_handoff_url("cmd.exe /c calc").is_err());
    }

    #[test]
    fn window_bounds_clamp_to_compact_work_area() {
        let normal = clamp_window_bounds((1280.0, 800.0), (640.0, 360.0), Some((1920.0, 1040.0)));
        assert_eq!(normal.initial, (1280.0, 800.0));
        assert_eq!(normal.minimum, (640.0, 360.0));

        let compact = clamp_window_bounds((1280.0, 800.0), (640.0, 360.0), Some((720.0, 370.0)));
        assert_eq!(compact.initial, (720.0, 370.0));
        assert_eq!(compact.minimum, (640.0, 360.0));

        let tiny = clamp_window_bounds((1280.0, 800.0), (640.0, 360.0), Some((500.0, 300.0)));
        assert_eq!(tiny.minimum, (500.0, 300.0));
        assert_eq!(tiny.initial, (500.0, 300.0));
    }

    #[test]
    fn startup_work_area_converts_physical_pixels_and_subtracts_window_frame() {
        use super::client_work_area_dips;

        assert_eq!(
            client_work_area_dips((1440, 852), (32, 72), 192),
            Some((704.0, 390.0)),
        );
        assert_eq!(
            client_work_area_dips((1920, 1038), (24, 60), 144),
            Some((1264.0, 652.0)),
        );
        assert_eq!(client_work_area_dips((200, 100), (0, 100), 96), None);
        let tiny = clamp_window_bounds((1280.0, 800.0), (640.0, 360.0), Some((300.0, 200.0)));
        assert_eq!(tiny.initial, (300.0, 200.0));
        assert_eq!(tiny.minimum, (300.0, 200.0));
    }

    #[test]
    fn scaled_bounds_do_not_double_scale_or_overflow() {
        use super::clamp_window_bounds_for_scale;

        // 1920x1080 @100% DPI work area, 150% app scale: window opens at <= work area.
        let b = clamp_window_bounds_for_scale(
            (1320.0, 840.0),
            (640.0, 360.0),
            Some((1920.0, 1040.0)),
            1.5,
        );
        assert_eq!(b.initial, (1280.0, 693.0));
        assert!(b.initial.0 * 1.5 <= 1920.0 && b.initial.1 * 1.5 <= 1040.0);
        assert_eq!(b.minimum, (640.0, 360.0));
        assert_eq!(b.minimum_os, (960.0, 540.0));

        // 720x370 DIP work area at 150%: logical 480x246, OS minimum never exceeds the screen.
        let c = clamp_window_bounds_for_scale(
            (1320.0, 840.0),
            (640.0, 360.0),
            Some((720.0, 370.0)),
            1.5,
        );
        assert_eq!(c.initial, (480.0, 246.0));
        assert_eq!(c.minimum, (480.0, 246.0));
        assert!(c.minimum_os.0 <= 720.0 && c.minimum_os.1 <= 370.0);

        // 100% scale keeps the previous behaviour; no work area keeps preferred sizes.
        let d = clamp_window_bounds_for_scale((1280.0, 800.0), (640.0, 360.0), None, 1.0);
        assert_eq!(d.initial, (1280.0, 800.0));
        assert_eq!(d.minimum_os, (640.0, 360.0));
    }

    #[test]
    fn scaled_minimum_preserves_pixels_when_the_platform_rounds() {
        use super::clamp_window_bounds_for_scale;

        for (scale, expected) in [(1.05, 378.0), (1.30, 468.0)] {
            let bounds = clamp_window_bounds_for_scale(
                (1280.0, 800.0),
                (640.0, 360.0),
                Some((1920.0, 1040.0)),
                scale,
            );
            for dpi_scale in [1.0, 1.5, 2.0] {
                let height_px = (bounds.minimum_os.1 * dpi_scale).round();
                assert_eq!(height_px, expected * dpi_scale);
            }
        }
    }

    #[test]
    fn scaled_window_centers_within_the_work_area() {
        use super::{PrimaryWorkArea, clamp_window_bounds_for_scale};

        let area = PrimaryWorkArea {
            origin: (20.0, 35.0),
            client_size: (720.0, 370.0),
        };
        let scale = 1.5;
        let bounds = clamp_window_bounds_for_scale(
            (1320.0, 840.0),
            (640.0, 360.0),
            Some(area.client_size),
            scale,
        );
        let scaled = (bounds.initial.0 * scale, bounds.initial.1 * scale);
        assert_eq!(area.centered_position(scaled), (20.0, 35.5));
    }
}
