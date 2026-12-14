//! Offline, opt-in native diagnostic. No AppPaths, persisted settings, HTTP or desktop capture.
use iced::{
    Element, Length, Task, Theme,
    widget::{container, text},
};
use wallora_core::domain::BackdropMode;

#[derive(Debug, Clone)]
enum ProbeMessage {
    Open(iced::window::Id),
    Inspect(iced::window::Id),
    Finish,
}

pub(super) fn run() -> iced::Result {
    iced::application(
        || ((), Task::none()),
        |_: &mut (), message| match message {
            ProbeMessage::Open(id) => Task::perform(
                async move { tokio::time::sleep(std::time::Duration::from_millis(180)).await; id },
                ProbeMessage::Inspect,
            ),
            ProbeMessage::Inspect(id) => iced::window::run(id, |window| {
                let allowed = wallora_windows::system_transparency_enabled() && !wallora_windows::system_high_contrast();
                let accepted = wallora_windows::apply_window_vibrancy(window, if allowed { BackdropMode::Acrylic } else { BackdropMode::Solid });
                let readback = wallora_windows::window_material_readback(window);
                let alpha = iced_wgpu::window::compositor::configured_alpha_mode();
                let opaque = crate::widgets::glass_shader::surface_alpha_opaque();
                let capture = iced_wgpu::window::compositor::frame_capture_supported();
                println!("Wallora native material probe: requested=Acrylic os_allows={allowed} dwm_accepted={accepted} configured_alpha={alpha:?} surface_opaque_or_unknown={opaque} frame_capture={capture} native_eligible={} dwm_readback=(composition,backdrop,corner,maximized):{readback:?}", allowed && accepted && !opaque);
            }).map(|()| ProbeMessage::Finish),
            ProbeMessage::Finish => iced::exit(),
        },
        probe_view,
    )
    .subscription(|_| iced::window::open_events().map(ProbeMessage::Open))
    .title("Wallora material diagnostic")
    .theme(|_: &()| Theme::Dark)
    .style(|_, _| iced::theme::Style { background_color: iced::Color::TRANSPARENT, text_color: iced::Color::WHITE })
    .window(iced::window::Settings {
        size: iced::Size::new(340.0, 160.0), transparent: true, decorations: false,
        platform_specific: iced::window::settings::PlatformSpecific {
            undecorated_shadow: true,
            corner_preference: iced::window::settings::platform::CornerPreference::Round, ..Default::default()
        }, ..Default::default()
    }).run()
}

fn probe_view(_: &()) -> Element<'_, ProbeMessage> {
    container(text("Checking window material").size(16))
        .center(Length::Fill)
        .into()
}
