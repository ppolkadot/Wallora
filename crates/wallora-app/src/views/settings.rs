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

use crate::icons::Icon;
use crate::message::{Message, ProxyModeChoice};
use crate::theme::{
    FONT_MEDIUM, FONT_MONO, FONT_SEMIBOLD, apple_progress_style, apple_slider_style,
    apple_toggler_style, badge_chip_style, input_style, palette, pill_button_style,
    primary_button_style, secondary_button_style, slim_scrollable_style, status_tint_style,
};
use crate::widgets::apple_chrome::{
    SegmentedItem, handoff_disclosure_row, segmented_control, settings_group, settings_row,
    toolbar_pill_button,
};
use crate::widgets::focus::{FocusRing, focusable_button_with_radius};

pub struct SettingsViewState<'a> {
    pub paths: &'a AppPaths,
    pub session: &'a SessionManager,
    pub ui_prefs: &'a UiPreferences,
    pub vibrancy_active: bool,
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

pub fn view<'a>(state: SettingsViewState<'a>) -> Element<'a, Message> {
    let defaults = state.session.browse_defaults();
    let config_path = state.paths.config_dir.display().to_string();
    let cache_path = state.paths.cache_dir.display().to_string();
    let data_path = state.paths.data_dir.display().to_string();
    let logs_path = state.paths.logs_dir.display().to_string();

    let effective_reduced_motion = state
        .ui_prefs
        .reduce_motion
        .unwrap_or(state.system_reduced_motion);
    let motion_subtitle = match state.ui_prefs.reduce_motion {
        None => {
            if state.system_reduced_motion {
                "Following Windows (Reduce motion enabled)"
            } else {
                "Following Windows (Full spring animations)"
            }
        }
        Some(true) => "Manual override: tile hover animation disabled",
        Some(false) => "Manual override: tile hover animation enabled",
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
            .width(Length::Fixed(140.0))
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
            .font(FONT_MONO)
            .color(palette::TEXT_PRIMARY),
        focusable_button_with_radius(
            Id::new("settings-ui-scale-reset"),
            button(text("Reset").size(12).font(FONT_MEDIUM))
                .padding([5, 9])
                .style(secondary_button_style()),
            (state.ui_prefs.ui_scale_percent != 100).then_some(Message::ResetUiScale),
            7.0,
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

    let window_controls = segmented_control(
        vec![
            SegmentedItem {
                id: Id::new("settings-controls-macos"),
                label: "macOS Traffic Lights",
                icon: None,
                active: state.ui_prefs.macos_traffic_lights,
                message: Message::ToggleMacosTrafficLights(true),
            },
            SegmentedItem {
                id: Id::new("settings-controls-native"),
                label: "Native Windows",
                icon: None,
                active: !state.ui_prefs.macos_traffic_lights,
                message: Message::ToggleMacosTrafficLights(false),
            },
        ],
        true,
    );

    let motion_controls = row![
        FocusRing::new(
            Id::new("settings-motion-toggle"),
            toggler(effective_reduced_motion)
                .on_toggle(Message::ToggleReduceMotion)
                .size(24.0)
                .style(apple_toggler_style()),
        )
        .radius(999.0)
        .on_activate(Message::ToggleReduceMotion(!effective_reduced_motion)),
        focusable_button_with_radius(
            Id::new("settings-motion-system"),
            button(text("Match Windows").size(12).font(FONT_MEDIUM))
                .padding([5, 9])
                .style(pill_button_style(state.ui_prefs.reduce_motion.is_none())),
            Some(Message::ResetReduceMotionToSystem),
            7.0,
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let framing_controls = segmented_control(
        vec![
            SegmentedItem {
                id: Id::new("settings-framing-cover"),
                label: "Fill 16:10 (Cover)",
                icon: Some(Icon::AspectFill),
                active: state.ui_prefs.tile_fit_cover,
                message: Message::ToggleTileFitMode,
            },
            SegmentedItem {
                id: Id::new("settings-framing-contain"),
                label: "Whole Image (Fit)",
                icon: Some(Icon::AspectFit),
                active: !state.ui_prefs.tile_fit_cover,
                message: Message::ToggleTileFitMode,
            },
        ],
        true,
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

    let vibrancy_note = if state.ui_prefs.backdrop_mode == BackdropMode::Solid {
        "Solid high-contrast backdrop active (shader disabled)"
    } else if state.vibrancy_active {
        "Windows 11 DWM vibrancy active"
    } else {
        "Windows vibrancy unavailable. Using solid surfaces."
    };

    let appearance_group = settings_group(
        "Appearance & Accessibility",
        Some(
            "Tahoe Liquid Glass rendering, display scaling (Ctrl + / - / 0), and comfort controls.",
        ),
        vec![
            settings_row(
                "Interface Scale",
                Some("Scale text, spacing, and chrome between 90% and 150%"),
                scale_controls.into(),
            ),
            settings_row("Window Material", Some(vibrancy_note), material_controls),
            settings_row(
                "Window Controls",
                Some("Frameless macOS traffic lights or standard Windows title bar"),
                window_controls,
            ),
            settings_row(
                "Reduce Motion",
                Some(motion_subtitle),
                motion_controls.into(),
            ),
            settings_row(
                "Default Tile Framing",
                Some("Crop edge-to-edge or show full original aspect ratio"),
                framing_controls,
            ),
            settings_row(
                "Always Show Tile Metadata",
                Some("Keep resolution and purity badges visible without hovering"),
                always_meta_control.into(),
            ),
        ],
    );

    let source_label = match (
        state.session.active_account(),
        state.session.user_settings(),
    ) {
        (Some(acct), Some(_)) => format!("Applied from upstream account (@{})", acct.username),
        (Some(acct), None) => format!(
            "Signed in as @{} (upstream settings not yet loaded; using guest defaults)",
            acct.username
        ),
        _ => {
            "Guest defaults (sign in under Account to load upstream Wallhaven defaults)".to_string()
        }
    };

    let category_chips =
        row![
            container(text("General").size(11).font(FONT_MEDIUM).color(
                if defaults.categories.general {
                    palette::SUCCESS
                } else {
                    palette::TEXT_SECONDARY
                }
            ))
            .padding([3, 8])
            .style(badge_chip_style(if defaults.categories.general {
                palette::SUCCESS
            } else {
                palette::MUTED
            })),
            container(text("Anime").size(11).font(FONT_MEDIUM).color(
                if defaults.categories.anime {
                    palette::SUCCESS
                } else {
                    palette::TEXT_SECONDARY
                }
            ))
            .padding([3, 8])
            .style(badge_chip_style(if defaults.categories.anime {
                palette::SUCCESS
            } else {
                palette::MUTED
            })),
            container(text("People").size(11).font(FONT_MEDIUM).color(
                if defaults.categories.people {
                    palette::SUCCESS
                } else {
                    palette::TEXT_SECONDARY
                }
            ))
            .padding([3, 8])
            .style(badge_chip_style(if defaults.categories.people {
                palette::SUCCESS
            } else {
                palette::MUTED
            })),
        ]
        .spacing(6);

    let purity_chips =
        row![
            container(
                text("SFW")
                    .size(11)
                    .font(FONT_MEDIUM)
                    .color(if defaults.purity.sfw {
                        palette::SUCCESS
                    } else {
                        palette::TEXT_SECONDARY
                    })
            )
            .padding([3, 8])
            .style(badge_chip_style(if defaults.purity.sfw {
                palette::SUCCESS
            } else {
                palette::MUTED
            })),
            container(text("Sketchy").size(11).font(FONT_MEDIUM).color(
                if defaults.purity.sketchy {
                    palette::WARNING
                } else {
                    palette::TEXT_SECONDARY
                }
            ))
            .padding([3, 8])
            .style(badge_chip_style(if defaults.purity.sketchy {
                palette::WARNING
            } else {
                palette::MUTED
            })),
            container(
                text("NSFW")
                    .size(11)
                    .font(FONT_MEDIUM)
                    .color(if defaults.purity.nsfw {
                        palette::ERROR_TEXT
                    } else {
                        palette::TEXT_SECONDARY
                    })
            )
            .padding([3, 8])
            .style(badge_chip_style(if defaults.purity.nsfw {
                palette::ERROR_TEXT
            } else {
                palette::MUTED
            })),
        ]
        .spacing(6);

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
        text(source_label)
            .size(12)
            .color(palette::TEXT_SECONDARY)
            .into(),
        settings_row("Categories", None, category_chips.into()),
        settings_row("Purity", None, purity_chips.into()),
        settings_row(
            "Feed Layout",
            None,
            text(format!(
                "{} / page · {} thumbs · Toplist {}",
                defaults.per_page,
                defaults.thumb_size,
                defaults.toplist_range.as_param()
            ))
            .size(12)
            .font(FONT_MONO)
            .color(palette::TEXT_SECONDARY)
            .into(),
        ),
        settings_row(
            "Resolutions & Ratios",
            None,
            text(format!("{resolutions_summary} · {ratios_summary}"))
                .size(12)
                .font(FONT_MONO)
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
            .font(FONT_MONO)
            .color(palette::TEXT_SECONDARY)
            .into(),
        ));
    }

    upstream_rows.push(handoff_disclosure_row(
        Id::new("settings-open-upstream"),
        "Upstream Wallhaven account settings",
        "Account defaults and blacklists are read-only via API; edit them on wallhaven.cc.",
        "Open on wallhaven.cc",
        Message::OpenUpstreamSettings,
    ));

    let upstream_group = settings_group(
        "Upstream Wallhaven Defaults",
        Some("Read-only browse preferences synced from your Wallhaven session."),
        upstream_rows,
    );

    let mode_row = [
        ProxyModeChoice::System,
        ProxyModeChoice::Direct,
        ProxyModeChoice::Manual,
    ]
    .into_iter()
    .fold(row![].spacing(6), |r, mode| {
        let active = state.proxy_mode == mode;
        let id = match mode {
            ProxyModeChoice::System => Id::new("settings-proxy-system"),
            ProxyModeChoice::Direct => Id::new("settings-proxy-direct"),
            ProxyModeChoice::Manual => Id::new("settings-proxy-manual"),
        };
        let btn = button(text(mode.label()).size(12).font(FONT_MEDIUM))
            .padding([6, 12])
            .style(pill_button_style(active));
        r.push(focusable_button_with_radius(
            id,
            btn,
            Some(Message::ProxyModeSelected(mode)),
            8.0,
        ))
    })
    .wrap()
    .vertical_spacing(6);

    let mut proxy_rows: Vec<Element<'a, Message>> = vec![settings_row(
        "Proxy Mode",
        Some("Preserved across account sign-out and switches"),
        mode_row.into(),
    )];
    if state.proxy_mode == ProxyModeChoice::Manual {
        proxy_rows.push(
            FocusRing::observe_child(
                text_input("http://127.0.0.1:8080", state.proxy_url_input)
                    .id(Id::new("settings-proxy-url-input"))
                    .on_input(Message::ProxyUrlChanged)
                    .on_submit(Message::ApplyProxy)
                    .style(input_style())
                    .padding(8),
            )
            .into(),
        );
    }
    proxy_rows.push(
        row![focusable_button_with_radius(
            Id::new("settings-apply-proxy"),
            button(text("Apply proxy").size(12).font(FONT_SEMIBOLD))
                .padding([7, 14])
                .style(primary_button_style()),
            Some(Message::ApplyProxy),
            9.0,
        ),]
        .into(),
    );
    if let Some((is_error, msg)) = state.proxy_feedback {
        let color = if *is_error {
            palette::ERROR_TEXT
        } else {
            palette::SUCCESS
        };
        proxy_rows.push(
            container(text(msg.clone()).size(12).color(color))
                .padding([6, 10])
                .width(Length::Fill)
                .style(status_tint_style(color))
                .into(),
        );
    }

    let proxy_group = settings_group(
        "Local Network Proxy",
        Some(
            "Configure an explicit HTTP(S) proxy when behind Windows PAC/WPAD or per-protocol proxies.",
        ),
        proxy_rows,
    );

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
                        .font(FONT_MONO)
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
                        .color(palette::TEXT_SECONDARY)
                        .into(),
                );
            }
        }
    } else {
        cache_rows.push(
            container(
                text("Image cache unavailable in this window; images are not persisted to disk.")
                    .size(12)
                    .color(palette::WARNING),
            )
            .padding([6, 10])
            .width(Length::Fill)
            .style(status_tint_style(palette::WARNING))
            .into(),
        );
    }

    let mut cap_input = text_input("2", state.cache_cap_input)
        .id(Id::new("settings-cache-cap-input"))
        .on_input(Message::CacheCapInputChanged)
        .style(input_style())
        .padding(7)
        .width(Length::Fixed(110.0));
    let apply_btn = button(text("Apply cache size").size(12).font(FONT_SEMIBOLD))
        .padding([7, 14])
        .style(primary_button_style());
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
        Some("Thumbnails and preview images only; downloads remain untouched"),
        row![FocusRing::observe_child(cap_input), apply]
            .spacing(10)
            .align_y(Alignment::Center)
            .into(),
    ));
    if let Some((is_error, msg)) = state.cache_cap_feedback {
        let color = if *is_error {
            palette::ERROR_TEXT
        } else {
            palette::SUCCESS
        };
        cache_rows.push(
            container(text(msg.clone()).size(12).color(color))
                .padding([6, 10])
                .width(Length::Fill)
                .style(status_tint_style(color))
                .into(),
        );
    }
    cache_rows.push(
        text(format!(
            "Decoder limits: {} concurrent decodes · {} MiB decoded budget in flight",
            state.image_guard.decode_concurrency(),
            state.image_guard.decoded_bytes_budget() / (1024 * 1024)
        ))
        .size(11)
        .font(FONT_MONO)
        .color(palette::TEXT_SECONDARY)
        .into(),
    );

    let cache_group = settings_group(
        "Image Cache",
        Some("Least-recently-used disk cache bounded cleanly up to 10 GB."),
        cache_rows,
    );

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
                        .font(FONT_MEDIUM)
                        .color(palette::TEXT_PRIMARY),
                    text(path)
                        .size(11)
                        .font(FONT_MONO)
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
        "Application Directories & Diagnostics",
        Some("Wallora is an unofficial client and is not affiliated with Wallhaven.cc."),
        vec![
            copy_path_row("config", "Config directory", config_path),
            copy_path_row("data", "Data (SQLite)", data_path),
            copy_path_row("cache", "Cache directory", cache_path),
            copy_path_row("logs", "Logs directory", logs_path),
        ],
    );

    let body = column![
        text("Settings")
            .size(24)
            .font(FONT_SEMIBOLD)
            .color(palette::TEXT_PRIMARY),
        appearance_group,
        upstream_group,
        proxy_group,
        cache_group,
        diagnostics_group,
    ]
    .spacing(16)
    .width(Length::Fill);

    scrollable(
        container(container(body).width(Length::Fill).max_width(720.0))
            .width(Length::Fill)
            .center_x(Length::Fill),
    )
    .style(slim_scrollable_style())
    .height(Length::Fill)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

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
