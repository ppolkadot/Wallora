//! Windows-specific platform integrations for Wallora.

pub mod credentials;
pub mod file_publish;

pub use credentials::{DEFAULT_SERVICE_NAME, WindowsCredentialStore};
pub use file_publish::WindowsFilePublisher;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use url::Url;
use wallora_core::domain::BackdropMode;
#[cfg(target_os = "windows")]
use windows::Win32::Foundation::{FILETIME, HWND, RECT};
#[cfg(target_os = "windows")]
use windows::Win32::Graphics::Dwm::{
    DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
#[cfg(target_os = "windows")]
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
#[cfg(target_os = "windows")]
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
#[cfg(target_os = "windows")]
use windows::Win32::UI::Controls::MARGINS;
#[cfg(target_os = "windows")]
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem};
#[cfg(target_os = "windows")]
use windows::Win32::UI::Shell::ShellExecuteW;
#[cfg(target_os = "windows")]
use windows::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_OK, MessageBoxW, SPI_GETCLIENTAREAANIMATION, SPI_GETWORKAREA, SW_SHOWNORMAL,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW, WINDOW_EX_STYLE,
    WS_OVERLAPPEDWINDOW,
};
#[cfg(target_os = "windows")]
use windows::core::PCWSTR;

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

/// Queries the client area available to a decorated window on the primary display in logical DIPs.
pub fn primary_work_area_size() -> Option<(f32, f32)> {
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
        // SAFETY: This queries the primary display DPI without modifying the thread context.
        let dpi = unsafe { GetDpiForSystem() };
        let mut frame = RECT::default();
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
        client_work_area_dips(
            (rect.right - rect.left, rect.bottom - rect.top),
            (frame.right - frame.left, frame.bottom - frame.top),
            dpi,
        )
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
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

/// Applies dark titlebar / rounded corners and optional Windows 11 DWM Acrylic or Mica backdrop.
///
/// Returns `true` when translucent system backdrop (`Acrylic` or `Mica`) was successfully applied
/// so the caller can paint translucent glass surfaces; returns `false` for `BackdropMode::Solid`
/// or on OS builds where DWM system backdrops are unavailable.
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

        let dark_mode: i32 = 1;
        // SAFETY: `hwnd` is an active Win32 window handle from `HasWindowHandle` and `dark_mode`
        // matches `DWMWA_USE_IMMERSIVE_DARK_MODE`'s 4-byte `BOOL` payload.
        let _ = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const dark_mode).cast(),
                std::mem::size_of::<i32>() as u32,
            )
        };

        let corners = DWMWCP_ROUND;
        // SAFETY: `corners` matches `DWMWA_WINDOW_CORNER_PREFERENCE`'s 4-byte enum payload.
        let _ = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const corners).cast(),
                std::mem::size_of_val(&corners) as u32,
            )
        };

        if mode == BackdropMode::Solid {
            let none = DWMSBT_NONE;
            // SAFETY: `none` matches `DWMWA_SYSTEMBACKDROP_TYPE`'s 4-byte enum payload.
            let _ = unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    (&raw const none).cast(),
                    std::mem::size_of_val(&none) as u32,
                )
            };
            return false;
        }

        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        // SAFETY: `margins` is a valid stack-allocated `MARGINS` struct for `DwmExtendFrameIntoClientArea`.
        let extended = unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) }.is_ok();
        let backdrop = match mode {
            BackdropMode::Acrylic => DWMSBT_TRANSIENTWINDOW,
            BackdropMode::Mica => DWMSBT_MAINWINDOW,
            BackdropMode::Solid => DWMSBT_NONE,
        };
        // SAFETY: `backdrop` matches `DWMWA_SYSTEMBACKDROP_TYPE`'s 4-byte enum payload.
        let applied = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                (&raw const backdrop).cast(),
                std::mem::size_of_val(&backdrop) as u32,
            )
        }
        .is_ok();
        extended && applied
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, mode);
        false
    }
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

#[cfg(test)]
mod tests {
    use super::{clamp_window_bounds, validate_wallhaven_handoff_url};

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
}
