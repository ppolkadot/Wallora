#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod cache_host;
mod design_fonts;
mod hud;
mod icons;
#[cfg(target_os = "windows")]
mod material_probe;
mod message;
mod theme;
mod views;
mod widgets;

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer};
use wallora_core::storage::{AppPaths, SessionStorage, SqliteStore};

use crate::app::WalloraApp;
use crate::cache_host::CacheHost;

fn init_tracing(logs_dir: &Path) -> WorkerGuard {
    let file_appender = tracing_appender::rolling::daily(logs_dir, "wallora.log");
    let (non_blocking, guard) = tracing_appender::non_blocking(file_appender);

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new(
            "wallora_app=info,wallora_core=info,wallora_windows=info,iced_wgpu=info,warn",
        )
    });

    tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(non_blocking)
                .with_ansi(false)
                .with_filter(filter),
        )
        .init();

    guard
}

fn install_panic_hook(logs_dir: std::path::PathBuf) {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown location".to_string());
        let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "non-string panic payload".to_string()
        };

        let summary = format!("Wallora encountered a fatal error at {location}:\n{payload}");
        tracing::error!(%location, %payload, "unhandled panic");

        let panic_log_path = logs_dir.join("panic.log");
        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&panic_log_path)
        {
            let _ = writeln!(file, "{summary}");
        }

        if std::env::var_os("WALLORA_NO_PANIC_DIALOG").is_none() {
            let dialog_msg = format!(
                "{summary}\n\nDiagnostic logs were written to:\n{}",
                logs_dir.display()
            );
            wallora_windows::show_error_dialog("Wallora — Unexpected Error", &dialog_msg);
        }

        default_hook(info);
    }));
}

fn main() -> iced::Result {
    // Deliberately before AppPaths, caches, credential stores, providers or the normal launcher.
    #[cfg(target_os = "windows")]
    if std::env::args_os()
        .skip(1)
        .any(|arg| arg == "--probe-glass")
    {
        return material_probe::run();
    }
    let paths = match AppPaths::resolve().and_then(|p| {
        p.ensure_dirs()?;
        Ok(p)
    }) {
        Ok(paths) => paths,
        Err(err) => {
            let msg = format!("Failed to initialize Wallora application directories: {err}");
            wallora_windows::show_error_dialog("Wallora — Startup Error", &msg);
            std::process::exit(1);
        }
    };

    let _log_guard = init_tracing(&paths.logs_dir);
    install_panic_hook(paths.logs_dir.clone());
    tracing::info!(
        config_dir = %paths.config_dir.display(),
        cache_dir = %paths.cache_dir.display(),
        logs_dir = %paths.logs_dir.display(),
        "starting Wallora shell"
    );

    // The image cache actor lives on its own runtime so it outlives individual Iced tasks. A
    // failure to start it is not fatal: the app runs uncached with a warning notice.
    let cache_host = match CacheHost::new() {
        Ok(host) => Some(host),
        Err(err) => {
            tracing::error!(reason = %err, "could not start the image cache runtime");
            None
        }
    };

    // One read of the persisted shell preferences drives startup chrome and sizing.
    let ui_scale = SqliteStore::open(&paths.db_path())
        .and_then(|db| db.load_local_preferences())
        .map(|prefs| prefs.ui.ui_scale())
        .unwrap_or_else(|_| wallora_core::domain::UiPreferences::default().ui_scale());

    // Iced opens the OS window at `size * ui_scale` DIPs but passes `min_size` through unscaled,
    // so both are derived from a work area expressed in the scaled logical space.
    let work_area = wallora_windows::primary_work_area(false);
    let window_bounds = wallora_windows::clamp_window_bounds_for_scale(
        crate::widgets::gallery_grid::DEFAULT_WINDOW_SIZE,
        crate::widgets::gallery_grid::COMPACT_MIN_WINDOW_SIZE,
        work_area.map(|area| area.client_size),
        ui_scale,
    );
    let initial_size = iced::Size::new(window_bounds.initial.0, window_bounds.initial.1);
    let min_size = iced::Size::new(window_bounds.minimum_os.0, window_bounds.minimum_os.1);
    // Iced's built-in centering uses the unscaled size and the full monitor. Use the actual
    // client size and work area so scaled windows and non-bottom taskbars both fit at launch.
    let position = work_area.map_or(iced::window::Position::Default, |area| {
        let (x, y) = area.centered_position((
            initial_size.width * ui_scale,
            initial_size.height * ui_scale,
        ));
        iced::window::Position::Specific(iced::Point::new(x, y))
    });

    let boot_host = cache_host.clone();
    let result = iced::application(
        move || {
            WalloraApp::boot_interactive_with_size(paths.clone(), boot_host.clone(), initial_size)
        },
        WalloraApp::update,
        WalloraApp::view,
    )
    .title(WalloraApp::title)
    .theme(WalloraApp::theme)
    .subscription(WalloraApp::subscription)
    .window(iced::window::Settings {
        size: initial_size,
        min_size: Some(min_size),
        position,
        transparent: true,
        // Wallora always draws its own traffic-light caption.
        decorations: false,
        platform_specific: iced::window::settings::PlatformSpecific {
            undecorated_shadow: true,
            corner_preference: iced::window::settings::platform::CornerPreference::Round,
            ..Default::default()
        },
        ..Default::default()
    })
    .default_font(theme::FONT_REGULAR)
    .font(design_fonts::POLARIS_REGULAR)
    .font(design_fonts::POLARIS_MEDIUM)
    .font(design_fonts::POLARIS_SEMIBOLD)
    .antialiasing(true)
    .style(WalloraApp::style)
    .scale_factor(WalloraApp::scale_factor)
    .run();

    // Orderly cache shutdown: stop admissions, join writers, then release the root lock.
    if let Some(host) = cache_host {
        host.shutdown();
    }
    result
}
