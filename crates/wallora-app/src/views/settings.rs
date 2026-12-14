use iced::widget::{
    Id, button, column, container, progress_bar, row, scrollable, slider, text, text_input, toggler,
};
use iced::{Alignment, Element, Length};
use wallora_core::domain::{
    BackdropMode, CacheCapError, HARD_MAX_CACHE_CAP_BYTES, MAX_UI_SCALE_PERCENT,
    MIN_UI_SCALE_PERCENT, UiPreferences,
};
use wallora_core::services::cache::CacheStats;
use wallora_core::services::{ImageGuard, SessionManager};
use wallora_core::storage::AppPaths;

use crate::icons::{Icon, icon};
use crate::message::{Message, ProxyModeChoice, Route};
use crate::theme::{
    FONT_MEDIUM, FONT_SEMIBOLD, apple_progress_style, apple_slider_style, apple_toggler_style,
    input_style, palette, pill_button_style, secondary_button_style, slim_scrollable_style,
};
use crate::widgets::apple_chrome::{
    SegmentedItem, handoff_disclosure_row, handoff_disclosure_stacked, segmented_control,
    settings_group, toolbar_pill_button,
};
use crate::widgets::focus::{FocusRing, focusable_button_with_radius};
use crate::widgets::scroll_chain::page_scroller;

/// Scrollable carrying the whole Settings page.
pub const SCROLL_ID: &str = "settings-scroll";

pub struct SettingsViewState<'a> {
    /// Available logical width after the shell removes navigation and gutters.
    pub content_width: f32,
    pub active_section: &'static str,
    pub paths: &'a AppPaths,
    pub session: &'a SessionManager,
    pub ui_prefs: &'a UiPreferences,
    pub vibrancy_active: bool,
    pub glass_mode: crate::theme::GlassMode,
    pub system_reduced_motion: bool,
    pub proxy_mode: ProxyModeChoice,
    pub proxy_url_input: &'a str,
    pub proxy_feedback: Option<&'a (bool, String)>,
    pub cache_available: bool,
    pub cache_cap_input: &'a str,
    pub cache_cap_feedback: Option<&'a (bool, String)>,
    pub cache_cap_busy: bool,
    pub cache_stats: Option<&'a CacheStats>,
    pub image_guard: &'a ImageGuard,
}

const BYTES_PER_GB: u64 = 1_000_000_000;
const BYTES_PER_MB: u64 = 1_000_000;

/// Parses a decimal gigabyte amount (for example `2`, `2.5`, `0.25 GB`) into bytes.
///
/// 1 GB is 1,000,000,000 bytes, so the 10 GB hard maximum is exactly `10`. Amounts too large for
/// `u64` saturate so the caller reports them as exceeding the hard maximum.
pub(crate) fn parse_cache_cap_gb(raw: &str) -> Result<u64, String> {
    let trimmed = raw.trim();
    let trimmed = trimmed
        .strip_suffix("GB")
        .or_else(|| trimmed.strip_suffix("gb"))
        .or_else(|| trimmed.strip_suffix("Gb"))
        .unwrap_or(trimmed)
        .trim();
    let invalid = || "Enter the cache size in GB, for example 2 or 2.5.".to_string();
    if trimmed.is_empty() {
        return Err(invalid());
    }
    let (whole, fraction) = match trimmed.split_once('.') {
        Some((whole, fraction)) => (whole, fraction),
        None => (trimmed, ""),
    };
    if (whole.is_empty() && fraction.is_empty())
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(invalid());
    }
    if fraction.len() > 9 {
        return Err("Use at most 9 decimal places.".to_string());
    }
    let whole_gb = if whole.is_empty() {
        0
    } else {
        whole.parse::<u64>().unwrap_or(u64::MAX)
    };
    let mut padded = fraction.to_string();
    while padded.len() < 9 {
        padded.push('0');
    }
    let fraction_bytes = padded.parse::<u64>().map_err(|_| invalid())?;
    Ok(whole_gb
        .saturating_mul(BYTES_PER_GB)
        .saturating_add(fraction_bytes))
}

/// Formats a byte count as exact decimal GB for the cap input (`2000000000` -> `2`).
pub(crate) fn format_cap_gb(bytes: u64) -> String {
    let whole = bytes / BYTES_PER_GB;
    let fraction = bytes % BYTES_PER_GB;
    if fraction == 0 {
        return whole.to_string();
    }
    let digits = format!("{fraction:09}");
    format!("{whole}.{}", digits.trim_end_matches('0'))
}

/// Formats a byte count for status text (`1.50 GB`, `12.3 MB`, `512 B`).
pub(crate) fn format_size(bytes: u64) -> String {
    if bytes >= BYTES_PER_GB {
        format!("{:.2} GB", bytes as f64 / BYTES_PER_GB as f64)
    } else if bytes >= BYTES_PER_MB {
        format!("{:.1} MB", bytes as f64 / BYTES_PER_MB as f64)
    } else {
        format!("{bytes} B")
    }
}

/// User-facing text for a rejected cache cap request.
pub(crate) fn describe_cache_cap_error(error: &CacheCapError) -> String {
    match error {
        CacheCapError::Zero => "The cache size must be greater than zero.".to_string(),
        CacheCapError::ExceedsHardMax { .. } => format!(
            "The cache size cannot exceed {} GB.",
            format_cap_gb(HARD_MAX_CACHE_CAP_BYTES)
        ),
    }
}

/// Status line under the material picker, naming the surface mode that actually resolved.
pub fn vibrancy_note(
    mode: crate::theme::GlassMode,
    backdrop: BackdropMode,
    vibrancy_active: bool,
) -> &'static str {
    use crate::theme::GlassMode;
    match mode {
        GlassMode::Solid => "High contrast is on. Wallora uses opaque surfaces.",
        GlassMode::Frosted if backdrop == BackdropMode::Solid => "Solid selected. No transparency.",
        GlassMode::Glass if vibrancy_active && backdrop == BackdropMode::Mica => {
            "Windows Mica uses your desktop wallpaper, not windows behind Wallora."
        }
        GlassMode::Glass if vibrancy_active => "Windows Acrylic blurs what is behind Wallora.",
        GlassMode::Frosted | GlassMode::Glass => {
            "Windows transparency is off or unavailable. Using an opaque surface."
        }
    }
}

/// Read-only preferences are values, not switches. The glyph communicates state without colour.
fn state_value<'a>(label: &'static str, on: bool) -> Element<'a, Message> {
    let ink = if on {
        palette::TEXT_PRIMARY
    } else {
        palette::TEXT_SECONDARY
    };
    row![
        icon(if on { Icon::Check } else { Icon::Close }, 12.0, ink),
        text(label).size(12).font(FONT_SEMIBOLD).color(ink),
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .into()
}

const STACK_ROWS_BELOW: f32 = 620.0;
pub(super) const PROVIDER_TARGET: &str = "settings-provider-account";

const JUMP_LINKS: [(&str, &str); 7] = [
    ("Appearance", "settings-backdrop-acrylic"),
    ("Gallery", "settings-framing-cover"),
    ("Wallhaven defaults", PROVIDER_TARGET),
    ("Network proxy", "settings-proxy-system"),
    ("Image cache", "settings-cache-cap-input"),
    ("Local folders", "settings-copy-path-config"),
    ("About", "settings-about"),
];

/// Locate the section at the top of the actual scroll viewport. Text wraps, font scaling
/// and variable diagnostics change the bounds, so no row counts or pixel offsets are assumed.
pub(crate) fn visible_section() -> impl iced::advanced::widget::Operation<&'static str> {
    SectionAtTop::default()
}

#[derive(Default)]
struct SectionAtTop {
    top: Option<f32>,
    bottom: bool,
    selected: Option<&'static str>,
}

impl iced::advanced::widget::Operation<&'static str> for SectionAtTop {
    fn traverse(
        &mut self,
        visit: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation<&'static str>),
    ) {
        visit(self);
    }
    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: iced::Rectangle,
        content: iced::Rectangle,
        translation: iced::Vector,
        _: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        if id == Some(&Id::new(SCROLL_ID)) {
            self.top = Some(bounds.y + translation.y + 8.0);
            let max = (content.height - bounds.height).max(0.0);
            self.bottom = max > 1.0 && translation.y >= max - 1.0;
        }
    }
    fn container(&mut self, id: Option<&Id>, bounds: iced::Rectangle) {
        let Some(top) = self.top else {
            return;
        };
        if let Some((_, target)) = JUMP_LINKS
            .iter()
            .find(|(_, target)| id == Some(&section_id(target)))
            && (self.selected.is_none() || self.bottom || bounds.y <= top)
        {
            self.selected = Some(*target);
        }
    }
    fn finish(&self) -> iced::advanced::widget::operation::Outcome<&'static str> {
        self.selected.map_or(
            iced::advanced::widget::operation::Outcome::None,
            iced::advanced::widget::operation::Outcome::Some,
        )
    }
}
fn section_id(target: &str) -> Id {
    Id::from(format!("settings-section-{target}"))
}

fn settings_index<'a>(active_section: &str) -> Element<'a, Message> {
    let mut links = row![].spacing(3);
    for (label, target) in JUMP_LINKS {
        let selected = target == active_section;
        let link = button(text(label).size(12).font(FONT_SEMIBOLD))
            .padding([4, 7])
            .style(pill_button_style(selected));
        links = links.push(focusable_button_with_radius(
            Id::from(format!("settings-jump-{target}")),
            link,
            Some(Message::SettingsJump(target)),
            999.0,
        ));
    }
    links.wrap().vertical_spacing(4).into()
}

pub(super) fn preference_row<'a>(
    stacked: bool,
    label: &'a str,
    hint: Option<&'a str>,
    value: Element<'a, Message>,
) -> Element<'a, Message> {
    let mut copy = column![
        text(label)
            .size(13)
            .font(FONT_MEDIUM)
            .color(palette::TEXT_PRIMARY)
    ]
    .spacing(3);
    if let Some(hint) = hint {
        copy = copy.push(
            text(hint)
                .size(12)
                .font(FONT_SEMIBOLD)
                .color(palette::TEXT_SECONDARY)
                .wrapping(text::Wrapping::WordOrGlyph),
        );
    }
    if stacked {
        column![copy, value].spacing(8).width(Length::Fill).into()
    } else {
        row![
            copy.width(Length::FillPortion(9)),
            container(value).align_right(Length::FillPortion(8))
        ]
        .spacing(16)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
    }
}

fn feedback<'a>(error: bool, message: &'a str) -> Element<'a, Message> {
    let ink = if error {
        palette::ERROR_TEXT
    } else {
        palette::SUCCESS
    };
    row![
        icon(if error { Icon::Close } else { Icon::Check }, 14.0, ink),
        text(message)
            .size(12)
            .font(FONT_SEMIBOLD)
            .color(ink)
            .wrapping(text::Wrapping::WordOrGlyph)
    ]
    .spacing(7)
    .align_y(Alignment::Center)
    .into()
}

pub fn view<'a>(state: SettingsViewState<'a>) -> Element<'a, Message> {
    let stacked = state.content_width < STACK_ROWS_BELOW;
    let settings_row = |label, hint, control| preference_row(stacked, label, hint, control);
    let defaults = state.session.browse_defaults();
    let config_path = state.paths.config_dir.display().to_string();
    let cache_path = state.paths.cache_dir.display().to_string();
    let data_path = state.paths.data_dir.display().to_string();
    let logs_path = state.paths.logs_dir.display().to_string();

    let motion_subtitle = if state.glass_mode == crate::theme::GlassMode::Solid {
        "Windows High Contrast is on. Animations stay off."
    } else if state.ui_prefs.reduce_motion.is_none() && state.system_reduced_motion {
        "Windows currently reduces motion."
    } else if state.ui_prefs.reduce_motion.is_none() {
        "Windows currently allows animations."
    } else {
        "Choose whether animations follow Windows or use your own preference."
    };

    let scale = state.ui_prefs.ui_scale_percent;
    let scale_controls = row![
        FocusRing::new(
            Id::new("settings-ui-scale"),
            slider(
                MIN_UI_SCALE_PERCENT..=MAX_UI_SCALE_PERCENT,
                scale,
                Message::SetUiScalePercent
            )
            .step(5u16)
            .width(Length::Fixed(if stacked { 108.0 } else { 140.0 }))
            .height(24)
            .style(apple_slider_style()),
        )
        .focus_on_click(true)
        .on_arrow_adjust(
            Message::SetUiScalePercent(scale.saturating_sub(5).max(MIN_UI_SCALE_PERCENT)),
            Message::SetUiScalePercent(scale.saturating_add(5).min(MAX_UI_SCALE_PERCENT)),
        ),
        text(format!("{scale}%"))
            .size(12)
            .font(FONT_SEMIBOLD)
            .color(palette::TEXT_PRIMARY),
        focusable_button_with_radius(
            Id::new("settings-ui-scale-reset"),
            button(text("Reset").size(12).font(FONT_SEMIBOLD))
                .padding([7, 12])
                .style(secondary_button_style()),
            (state.ui_prefs.ui_scale_percent != 100).then_some(Message::ResetUiScale),
            999.0
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let material_controls = segmented_control(
        vec![
            SegmentedItem {
                id: Id::new("settings-backdrop-acrylic"),
                label: "Acrylic",
                icon: None,
                active: state.ui_prefs.backdrop_mode == BackdropMode::Acrylic,
                message: Message::SetBackdropMode(BackdropMode::Acrylic),
            },
            SegmentedItem {
                id: Id::new("settings-backdrop-mica"),
                label: "Mica",
                icon: None,
                active: state.ui_prefs.backdrop_mode == BackdropMode::Mica,
                message: Message::SetBackdropMode(BackdropMode::Mica),
            },
            SegmentedItem {
                id: Id::new("settings-backdrop-solid"),
                label: "Solid",
                icon: None,
                active: state.ui_prefs.backdrop_mode == BackdropMode::Solid,
                message: Message::SetBackdropMode(BackdropMode::Solid),
            },
        ],
        true,
    );

    let motion_controls = segmented_control(
        [
            (None, "Match Windows", "settings-motion-system"),
            (Some(true), "On", "settings-motion-toggle"),
            (Some(false), "Off", "settings-motion-off"),
        ]
        .into_iter()
        .map(|(choice, label, id)| SegmentedItem {
            id: Id::new(id),
            label,
            icon: None,
            active: state.ui_prefs.reduce_motion == choice,
            message: choice.map_or(
                Message::ResetReduceMotionToSystem,
                Message::ToggleReduceMotion,
            ),
        })
        .collect(),
        true,
    );
    let framing_controls = crate::widgets::apple_chrome::thumbnail_framing_control(
        state.ui_prefs.tile_fit_cover,
        Id::new("settings-framing-cover"),
        Id::new("settings-framing-contain"),
        Message::SetTileFitMode,
    );
    let always_meta_control = FocusRing::new(
        Id::new("settings-always-show-meta"),
        toggler(state.ui_prefs.always_show_tile_meta)
            .on_toggle(Message::ToggleAlwaysShowMeta)
            .size(24.0)
            .style(apple_toggler_style()),
    )
    .radius(999.0)
    .on_activate(Message::ToggleAlwaysShowMeta(
        !state.ui_prefs.always_show_tile_meta,
    ));

    let vibrancy_note = vibrancy_note(
        state.glass_mode,
        state.ui_prefs.backdrop_mode,
        state.vibrancy_active,
    );

    let appearance_group = settings_group(
        "Appearance",
        None,
        vec![
            settings_row("Window material", Some(vibrancy_note), material_controls),
            settings_row(
                "Interface scale",
                Some("90–150%. Ctrl +, Ctrl − and Ctrl 0 adjust or reset the scale."),
                scale_controls.into(),
            ),
            settings_row("Reduce motion", Some(motion_subtitle), motion_controls),
        ],
    );
    let gallery_group = settings_group(
        "Gallery",
        None,
        vec![
            settings_row(
                "Thumbnail framing",
                Some("Fill crops to the preview. Fit shows the entire image."),
                framing_controls,
            ),
            settings_row(
                "Always show details",
                Some(
                    "Keep file details on the preview. Resolution and rating are always shown below it.",
                ),
                always_meta_control.into(),
            ),
        ],
    );

    let source_label = match (
        state.session.active_account(),
        state.session.user_settings(),
    ) {
        (Some(acct), Some(_)) => format!("Synced from @{}", acct.username),
        (Some(acct), None) => format!(
            "Using guest defaults until settings for @{} load.",
            acct.username
        ),
        _ => "Guest defaults. Sign in under Account to see your Wallhaven preferences.".to_string(),
    };

    let category_chips = row![
        state_value("General", defaults.categories.general),
        state_value("Anime", defaults.categories.anime),
        state_value("People", defaults.categories.people),
    ]
    .spacing(10)
    .wrap()
    .vertical_spacing(5);

    let purity_chips = row![
        state_value("SFW", defaults.purity.sfw),
        state_value("Sketchy", defaults.purity.sketchy),
        state_value("NSFW", defaults.purity.nsfw),
    ]
    .spacing(10)
    .wrap()
    .vertical_spacing(5);

    let resolutions_summary = if defaults.resolutions.is_empty() {
        "Any".to_string()
    } else {
        defaults
            .resolutions
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let ratios_summary = if defaults.aspect_ratios.is_empty() {
        "Any".to_string()
    } else {
        defaults
            .aspect_ratios
            .iter()
            .map(|r| r.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };

    let mut upstream_rows: Vec<Element<'a, Message>> = vec![
        row![
            column![
                text("Preference source")
                    .size(13)
                    .font(FONT_MEDIUM)
                    .color(palette::TEXT_PRIMARY),
                text(source_label)
                    .size(12)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_SECONDARY)
                    .wrapping(text::Wrapping::WordOrGlyph)
            ]
            .spacing(3)
            .width(Length::Fill),
            focusable_button_with_radius(
                Id::new(PROVIDER_TARGET),
                button(text("Account").size(12).font(FONT_SEMIBOLD))
                    .padding([6, 12])
                    .style(secondary_button_style()),
                Some(Message::Navigate(Route::Account)),
                999.0
            )
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .into(),
        settings_row("Categories", None, category_chips.into()),
        settings_row(
            "Purity",
            Some(if defaults.purity.nsfw {
                "Signed-in browsing starts with every rating on; change it from the filters."
            } else {
                "Guests browse SFW only. Sign in with an API key to unlock Sketchy and NSFW."
            }),
            purity_chips.into(),
        ),
        settings_row(
            "Feed layout",
            None,
            text(format!(
                "{} / page · {} thumbs · Toplist {}",
                defaults.per_page,
                defaults.thumb_size,
                defaults.toplist_range.as_param()
            ))
            .size(12)
            .font(FONT_SEMIBOLD)
            .color(palette::TEXT_SECONDARY)
            .into(),
        ),
        settings_row(
            "Resolutions and ratios",
            None,
            text(format!("{resolutions_summary} · {ratios_summary}"))
                .size(12)
                .font(FONT_SEMIBOLD)
                .color(palette::TEXT_SECONDARY)
                .into(),
        ),
    ];

    if let Some(settings) = state.session.user_settings() {
        upstream_rows.push(settings_row(
            "Blacklists",
            None,
            text(format!(
                "{} tags, {} users",
                settings.tag_blacklist.len(),
                settings.user_blacklist.len()
            ))
            .size(12)
            .font(FONT_SEMIBOLD)
            .color(palette::TEXT_SECONDARY)
            .into(),
        ));
    }

    let handoff = if stacked {
        handoff_disclosure_stacked
    } else {
        handoff_disclosure_row
    };
    upstream_rows.push(handoff(
        Id::new("settings-open-upstream"),
        "Account settings",
        "Edit your defaults and blacklists on the Wallhaven website.",
        "Open on wallhaven.cc",
        Message::OpenUpstreamSettings,
    ));

    let upstream_group = settings_group("Wallhaven defaults", None, upstream_rows);

    let mode_row = segmented_control(
        [
            (ProxyModeChoice::System, "System", "settings-proxy-system"),
            (ProxyModeChoice::Direct, "Direct", "settings-proxy-direct"),
            (ProxyModeChoice::Manual, "Manual", "settings-proxy-manual"),
        ]
        .into_iter()
        .map(|(mode, label, id)| SegmentedItem {
            id: Id::new(id),
            label: if state.content_width >= 820.0 {
                mode.label()
            } else {
                label
            },
            icon: None,
            active: state.proxy_mode == mode,
            message: Message::ProxyModeSelected(mode),
        })
        .collect(),
        true,
    );
    let mut proxy_rows: Vec<Element<'a, Message>> = vec![settings_row(
        "Connection",
        Some(
            "System uses Windows proxy settings. Direct bypasses the proxy. Applies across accounts.",
        ),
        mode_row,
    )];
    if state.proxy_mode == ProxyModeChoice::Manual {
        proxy_rows.push(settings_row(
            "Proxy address",
            Some("Use an HTTP or HTTPS URL."),
            FocusRing::observe_child(
                text_input("http://127.0.0.1:8080", state.proxy_url_input)
                    .id(Id::new("settings-proxy-url-input"))
                    .on_input(Message::ProxyUrlChanged)
                    .on_submit(Message::ApplyProxy)
                    .style(input_style())
                    .padding(8),
            )
            .into(),
        ));
    }
    let apply_proxy = focusable_button_with_radius(
        Id::new("settings-apply-proxy"),
        button(text("Apply proxy").size(12).font(FONT_SEMIBOLD))
            .padding([7, 12])
            .style(secondary_button_style()),
        Some(Message::ApplyProxy),
        999.0,
    );
    proxy_rows.push(container(apply_proxy).align_right(Length::Fill).into());
    if let Some((is_error, msg)) = state.proxy_feedback {
        proxy_rows.push(feedback(*is_error, msg));
    }
    let proxy_group = settings_group("Network proxy", None, proxy_rows);

    let mut cache_rows: Vec<Element<'a, Message>> = Vec::new();
    if state.cache_available {
        match state.cache_stats {
            Some(stats) => {
                let fraction = if stats.cap_bytes > 0 {
                    (stats.total_charged_bytes as f32 / stats.cap_bytes as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                cache_rows.push(
                    column![
                        progress_bar(0.0..=1.0, fraction)
                            .girth(6.0)
                            .style(apple_progress_style()),
                        text(format!(
                            "Using {} of {} ({} images, {} writing, {} awaiting deletion)",
                            format_size(stats.total_charged_bytes),
                            format_size(stats.cap_bytes),
                            stats.entry_count,
                            stats.live_reservations,
                            stats.pending_deletes,
                        ))
                        .size(12)
                        .font(FONT_SEMIBOLD)
                        .color(palette::TEXT_SECONDARY),
                    ]
                    .spacing(8)
                    .into(),
                );
            }
            None => {
                cache_rows.push(
                    text("Cache status is loading…")
                        .size(12)
                        .font(FONT_SEMIBOLD)
                        .color(palette::TEXT_SECONDARY)
                        .into(),
                );
            }
        }
    } else {
        cache_rows.push(feedback(
            true,
            "Image cache unavailable. Images aren't saved to disk in this window.",
        ));
    }

    let mut cap_input = text_input("e.g. 2", state.cache_cap_input)
        .id(Id::new("settings-cache-cap-input"))
        .on_input(Message::CacheCapInputChanged)
        .style(input_style())
        .padding(7)
        .width(Length::Fixed(110.0));
    let apply_btn = button(
        text(if state.cache_cap_busy {
            "Applying…"
        } else {
            "Apply limit"
        })
        .size(12)
        .font(FONT_SEMIBOLD),
    )
    .padding([7, 14])
    .style(secondary_button_style());
    if !state.cache_cap_busy {
        cap_input = cap_input.on_submit(Message::ApplyCacheCap);
    }
    let apply = focusable_button_with_radius(
        Id::new("settings-apply-cache-cap"),
        apply_btn,
        (!state.cache_cap_busy).then_some(Message::ApplyCacheCap),
        9.0,
    );
    cache_rows.push(settings_row(
        "Cache size (GB)",
        Some("Up to 10 GB for thumbnails and previews. Downloaded wallpapers are not affected."),
        row![FocusRing::observe_child(cap_input), apply]
            .spacing(8)
            .align_y(Alignment::Center)
            .wrap()
            .vertical_spacing(6)
            .into(),
    ));
    if let Some((is_error, msg)) = state.cache_cap_feedback {
        cache_rows.push(feedback(*is_error, msg));
    }
    cache_rows.push(
        text(format!(
            "Decoder limits: {} concurrent decodes · {} MiB decoded budget in flight",
            state.image_guard.decode_concurrency(),
            state.image_guard.decoded_bytes_budget() / (1024 * 1024)
        ))
        .size(11)
        .font(FONT_SEMIBOLD)
        .color(palette::TEXT_SECONDARY)
        .into(),
    );

    let cache_group = settings_group("Image cache", None, cache_rows);

    let copy_path_row =
        |id_suffix: &str, label: &'static str, path: String| -> Element<'a, Message> {
            let copy_btn = toolbar_pill_button(
                Id::from(format!("settings-copy-path-{id_suffix}")),
                Icon::Copy,
                "Copy",
                false,
                Some(Message::CopyDiagnosticPath(path.clone())),
            );
            row![
                column![
                    text(label)
                        .size(12)
                        .font(FONT_SEMIBOLD)
                        .color(palette::TEXT_PRIMARY),
                    text(path)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .size(12)
                        .font(FONT_SEMIBOLD)
                        .color(palette::TEXT_SECONDARY),
                ]
                .spacing(2)
                .width(Length::Fill),
                copy_btn,
            ]
            .spacing(10)
            .align_y(Alignment::Center)
            .into()
        };

    let diagnostics_group = settings_group(
        "Local folders",
        None,
        vec![
            copy_path_row("config", "Config directory", config_path),
            copy_path_row("data", "Data (SQLite)", data_path),
            copy_path_row("cache", "Cache directory", cache_path),
            copy_path_row("logs", "Logs directory", logs_path),
        ],
    );

    let about_group = settings_group(
        "About",
        None,
        vec![
            FocusRing::new(
                Id::new("settings-about"),
                settings_row(
                    "Typeface",
                    None,
                    text("Salted Flutters Polaris").size(13).into(),
                ),
            )
            .into(),
            text("Wallora is an unofficial client, not affiliated with Wallhaven.")
                .size(12)
                .font(FONT_SEMIBOLD)
                .color(palette::TEXT_SECONDARY)
                .into(),
        ],
    );
    let compact = state.content_width < 780.0;
    let mut body = column![].spacing(if stacked { 18 } else { 24 });
    if compact {
        body = body.push(settings_index(state.active_section));
    }
    for ((_, target), group) in JUMP_LINKS.iter().zip([
        appearance_group,
        gallery_group,
        upstream_group,
        proxy_group,
        cache_group,
        diagnostics_group,
        about_group,
    ]) {
        body = body.push(container(group).id(section_id(target)).width(Length::Fill));
    }
    let mut header = column![
        text("Settings")
            .size(if compact { 23 } else { 28 })
            .font(FONT_SEMIBOLD)
    ]
    .spacing(6);
    if !compact {
        header = header.push(settings_index(state.active_section));
    }
    let scroller = page_scroller(
        Id::new(SCROLL_ID),
        scrollable(container(body).width(Length::Fill).padding(iced::Padding {
            right: crate::widgets::gallery_grid::SCROLLBAR_RESERVE,
            ..iced::Padding::ZERO
        }))
        .id(Id::new(SCROLL_ID))
        .on_scroll(|_| Message::SettingsScrolled)
        .style(slim_scrollable_style())
        .height(Length::Fill),
    );
    column![
        header,
        iced::widget::rule::horizontal(1).style(crate::theme::subtle_rule_style()),
        scroller
    ]
    .spacing(if compact { 6 } else { 12 })
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jump_index_targets_are_unique_and_include_the_account_link() {
        use std::collections::HashSet;
        assert_eq!(
            JUMP_LINKS
                .iter()
                .map(|(_, target)| *target)
                .collect::<HashSet<_>>()
                .len(),
            JUMP_LINKS.len()
        );
        assert!(JUMP_LINKS.contains(&("Wallhaven defaults", PROVIDER_TARGET)));
    }
    #[test]
    fn actual_section_bounds_determine_the_visible_jump() {
        use iced::advanced::widget::Operation;
        use iced::advanced::widget::operation::Outcome;
        let mut section = SectionAtTop {
            top: Some(213.0),
            ..Default::default()
        };
        for (i, (_, target)) in JUMP_LINKS.iter().enumerate() {
            section.container(
                Some(&section_id(target)),
                iced::Rectangle {
                    y: i as f32 * 96.0,
                    ..Default::default()
                },
            );
        }
        assert!(matches!(section.finish(), Outcome::Some(PROVIDER_TARGET)));
        section.bottom = true;
        section.container(
            Some(&section_id("settings-about")),
            iced::Rectangle {
                y: 505.0,
                ..Default::default()
            },
        );
        assert!(matches!(section.finish(), Outcome::Some("settings-about")));
    }

    #[test]
    fn cache_cap_parser_accepts_decimal_gigabytes() {
        for (raw, bytes) in [
            ("2", 2_000_000_000),
            ("2.5", 2_500_000_000),
            (" 0.25 GB ", 250_000_000),
            (".5", 500_000_000),
            ("10", 10_000_000_000),
            ("10.000000000", 10_000_000_000),
            ("0.000000001", 1),
            ("3gb", 3_000_000_000),
        ] {
            assert_eq!(parse_cache_cap_gb(raw), Ok(bytes), "{raw:?}");
        }
    }

    #[test]
    fn cache_cap_parser_rejects_malformed_input_and_saturates_huge_values() {
        for raw in [
            "", "  ", "abc", "1.2.3", "-1", "+1", "1e3", ".", "2 GB GB", "1,5",
        ] {
            assert!(parse_cache_cap_gb(raw).is_err(), "{raw:?}");
        }
        assert!(parse_cache_cap_gb("1.0000000001").is_err());
        assert_eq!(parse_cache_cap_gb("99999999999999999999999"), Ok(u64::MAX));
        assert_eq!(
            parse_cache_cap_gb("18446744073.709551616"),
            Ok(u64::MAX),
            "values just past u64 must saturate"
        );
    }

    #[test]
    fn cache_cap_formatting_round_trips_exactly() {
        for bytes in [1, 1_500_000_000, 2_000_000_000, 10_000_000_000, 123_456_789] {
            assert_eq!(parse_cache_cap_gb(&format_cap_gb(bytes)), Ok(bytes));
        }
        assert_eq!(format_cap_gb(2_000_000_000), "2");
        assert_eq!(format_cap_gb(2_500_000_000), "2.5");
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(12_300_000), "12.3 MB");
        assert_eq!(format_size(1_500_000_000), "1.50 GB");
    }
}
