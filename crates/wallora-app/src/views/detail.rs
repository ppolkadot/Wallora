use std::path::Path;

use iced::advanced::widget::Tree;
use iced::widget::{
    Id, Space, button, column, container, image as iced_image, progress_bar, row, scrollable,
    stack, text, tooltip,
};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length};
use wallora_core::domain::{Category, Purity, Wallpaper, WallpaperId};
use wallora_core::provider::ProviderError;
use wallora_core::services::{
    CollectionUnsupportedAction, DetailUnsupportedAction, ProfileTagUnsupportedAction,
};

use crate::icons::{Icon, icon};
use crate::message::{DetailCopyTarget, GalleryKind, Message, Route};
use crate::theme::{
    FONT_MEDIUM, FONT_MONO, FONT_SEMIBOLD, apple_progress_style, badge_chip_style,
    bento_card_style, card_style, palette, pill_button_style, primary_button_style,
    secondary_button_style, slim_scrollable_style, status_tint_style, tooltip_style,
};
use crate::widgets::apple_chrome::{
    bento_stat_tile, handoff_disclosure_row, toolbar_icon_button, toolbar_pill_button,
};
use crate::widgets::aurora_shader::{aurora_box, palette_colors_from_hex};
use crate::widgets::focus::{FocusRing, ViewFrame, focusable_button, focusable_button_with_radius};

const BYTES_PER_GB: u64 = 1_000_000_000;
const BYTES_PER_MB: u64 = 1_000_000;
const BYTES_PER_KB: u64 = 1_000;

pub enum DetailPreviewView<'a> {
    Loading {
        fallback_used: bool,
    },
    Loaded {
        handle: &'a iced_image::Handle,
        stale: bool,
        fallback_used: bool,
    },
    Failed {
        message: &'a str,
    },
}

pub enum DetailDownloadView<'a> {
    Idle,
    PickingLocation,
    Downloading {
        target: &'a Path,
        bytes_written: u64,
        total_bytes: Option<u64>,
    },
    Saved {
        path: &'a Path,
        bytes_written: u64,
        collision_renamed: bool,
    },
    Failed {
        message: &'a str,
        part_path: Option<&'a Path>,
    },
}

pub struct DetailViewState<'a> {
    pub wallpaper_id: &'a WallpaperId,
    pub return_to: GalleryKind,
    pub metadata_loading: bool,
    pub metadata_error: Option<&'a ProviderError>,
    pub wallpaper: Option<&'a Wallpaper>,
    pub has_full_metadata: bool,
    pub is_guest: bool,
    pub offline_cached_visible: bool,
    pub compact_layout: bool,
    pub compact_height: bool,
    pub back_focus_id: &'a Id,
    pub save_focus_id: &'a Id,
    pub preview: DetailPreviewView<'a>,
    pub blurred_backdrop: Option<&'a iced_image::Handle>,
    pub actual_pixels: bool,
    /// Physical pixels per logical pixel (app UI scale × Windows DPI scale). 1:1 mode divides
    /// decoded image pixels by this so one image pixel maps to one screen pixel.
    pub device_pixel_ratio: f32,
    pub can_step_prev: bool,
    pub can_step_next: bool,
    pub web_tools_expanded: bool,
    pub solid_fallback: bool,
    pub download: DetailDownloadView<'a>,
    pub default_filename: Option<String>,
    pub copy_feedback: Option<&'a str>,
}

/// Logical size that shows `handle`'s decoded pixels 1:1 on screen, or `None` when the handle
/// carries no pixel dimensions.
pub(crate) fn actual_pixel_size(
    handle: &iced_image::Handle,
    device_pixel_ratio: f32,
) -> Option<(f32, f32)> {
    let iced_image::Handle::Rgba { width, height, .. } = handle else {
        return None;
    };
    if *width == 0 || *height == 0 {
        return None;
    }
    let ratio = if device_pixel_ratio.is_finite() && device_pixel_ratio > 0.0 {
        device_pixel_ratio
    } else {
        1.0
    };
    Some((*width as f32 / ratio, *height as f32 / ratio))
}

/// Formats a byte count cleanly for wallpaper metadata and download status.
pub(crate) fn format_file_size(bytes: u64) -> String {
    if bytes >= BYTES_PER_GB {
        format!("{:.2} GB", bytes as f64 / BYTES_PER_GB as f64)
    } else if bytes >= BYTES_PER_MB {
        format!("{:.1} MB", bytes as f64 / BYTES_PER_MB as f64)
    } else if bytes >= BYTES_PER_KB {
        format!("{:.1} KB", bytes as f64 / BYTES_PER_KB as f64)
    } else {
        format!("{bytes} B")
    }
}

/// Parses a `#RRGGBB` or `RRGGBB` hex string into an Iced `Color`.
pub(crate) fn parse_hex_color(raw: &str) -> Option<Color> {
    let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some(Color::from_rgb8(r, g, b))
}

fn purity_label(purity: Purity) -> (&'static str, Color) {
    match purity {
        Purity::Sfw => ("SFW", palette::SUCCESS),
        Purity::Sketchy => ("Sketchy", palette::WARNING),
        Purity::Nsfw => ("NSFW", palette::ERROR_TEXT),
    }
}

fn category_label(category: Category) -> &'static str {
    match category {
        Category::General => "General",
        Category::Anime => "Anime",
        Category::People => "People",
    }
}

pub fn view<'a>(state: DetailViewState<'a>) -> Element<'a, Message> {
    let back_label = match state.return_to {
        GalleryKind::Home => "Browse",
        GalleryKind::Search => "Search",
        GalleryKind::Collections => "Collections",
        GalleryKind::Tag => "Tag",
        GalleryKind::Uploader => "Uploader",
    };

    let back_btn = FocusRing::new(
        state.back_focus_id.clone(),
        button(
            row![
                icon(Icon::ChevronLeft, 13.0, palette::TEXT_PRIMARY),
                text(back_label).size(12).font(FONT_MEDIUM),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([7, 11])
        .on_press(Message::DetailBack)
        .style(secondary_button_style()),
    )
    .on_activate(Message::DetailBack);

    let prev_btn = toolbar_icon_button(
        Id::new("detail-prev"),
        Icon::ChevronLeft,
        "Previous wallpaper ([ or Left)",
        false,
        state.can_step_prev.then_some(Message::DetailStepPrev),
    );
    let next_btn = toolbar_icon_button(
        Id::new("detail-next"),
        Icon::ChevronRight,
        "Next wallpaper (] or Right)",
        false,
        state.can_step_next.then_some(Message::DetailStepNext),
    );
    let actual_btn = toolbar_pill_button(
        Id::new("detail-toggle-actual-size"),
        if state.actual_pixels {
            Icon::AspectFit
        } else {
            Icon::ActualSize
        },
        if state.actual_pixels { "Fit" } else { "1:1" },
        state.actual_pixels,
        Some(Message::DetailToggleActualPixels),
    );

    let refresh_btn = toolbar_pill_button(
        Id::new("detail-refresh"),
        Icon::Refresh,
        if state.metadata_loading {
            "Refreshing…"
        } else {
            "Refresh"
        },
        false,
        (!state.metadata_loading).then_some(Message::DetailRetryMetadata),
    );

    let top_bar = if state.compact_layout {
        let busy_saving = matches!(
            state.download,
            DetailDownloadView::PickingLocation | DetailDownloadView::Downloading { .. }
        );
        let can_save = state.has_full_metadata && !busy_saving;
        let save_label = match state.download {
            DetailDownloadView::PickingLocation => "Choosing location…",
            DetailDownloadView::Downloading { .. } => "Saving…",
            _ => "Save original",
        };
        let mut save_btn = button(
            row![
                icon(
                    Icon::Download,
                    13.0,
                    if can_save {
                        palette::CANVAS
                    } else {
                        palette::TEXT_SECONDARY
                    }
                ),
                text(save_label).size(12).font(FONT_SEMIBOLD),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 13])
        .style(primary_button_style());
        if can_save {
            save_btn = save_btn.on_press(Message::DetailDownloadOriginal);
        }
        let save_ring = FocusRing::new(state.save_focus_id.clone(), save_btn)
            .on_activate_maybe(can_save.then_some(Message::DetailDownloadOriginal));

        row![
            back_btn,
            prev_btn,
            next_btn,
            save_ring,
            text(format!("#{}", state.wallpaper_id.as_str()))
                .size(14)
                .font(FONT_MONO)
                .color(palette::TEXT_PRIMARY)
                .width(Length::Fill),
            actual_btn,
            refresh_btn,
        ]
        .spacing(8)
        .align_y(Alignment::Center)
    } else {
        row![
            back_btn,
            prev_btn,
            next_btn,
            text(format!("Wallpaper #{}", state.wallpaper_id.as_str()))
                .size(20)
                .font(FONT_SEMIBOLD)
                .color(palette::TEXT_PRIMARY)
                .width(Length::Fill),
            actual_btn,
            refresh_btn,
        ]
        .spacing(10)
        .align_y(Alignment::Center)
    };

    let gap = if state.compact_height { 8.0 } else { 12.0 };
    let below = |content: Element<'a, Message>| {
        container(content).padding(iced::Padding {
            bottom: gap,
            ..iced::Padding::ZERO
        })
    };

    let offline: Element<'a, Message> = if state.offline_cached_visible {
        below(
            container(
                row![
                    icon(Icon::WifiOff, 14.0, palette::WARNING),
                    text("Offline — showing cached wallpaper details")
                        .size(12)
                        .font(FONT_MEDIUM)
                        .color(palette::WARNING),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([8, 12])
            .width(Length::Fill)
            .style(status_tint_style(palette::WARNING))
            .into(),
        )
        .into()
    } else {
        Space::new().into()
    };

    let error: Element<'a, Message> = if let Some(err) = state.metadata_error {
        let mut actions = row![focusable_button(
            Id::new("detail-metadata-retry"),
            button(text("Retry").size(13).font(FONT_SEMIBOLD))
                .padding([6, 14])
                .style(primary_button_style()),
            Some(Message::DetailRetryMetadata),
        )]
        .spacing(10)
        .align_y(Alignment::Center);

        if state.is_guest && *err == ProviderError::Unauthorized {
            actions = actions.push(focusable_button(
                Id::new("detail-metadata-open-account"),
                button(text("Open Account").size(13).font(FONT_MEDIUM))
                    .padding([6, 14])
                    .style(secondary_button_style()),
                Some(Message::Navigate(Route::Account)),
            ));
        }

        let err_card = container(
            column![
                text("Could not load full wallpaper details")
                    .size(14)
                    .font(FONT_SEMIBOLD)
                    .color(palette::ERROR_TEXT),
                text(err.user_message())
                    .size(12)
                    .color(palette::TEXT_SECONDARY),
                actions,
            ]
            .spacing(8),
        )
        .padding(14)
        .width(Length::Fill)
        .style(card_style(palette::ERROR_TEXT, 1.0));

        below(err_card.into()).into()
    } else {
        Space::new().into()
    };

    let left_pane = build_preview_pane(&state);
    let right_pane = build_sidebar_pane(&state);

    let body: Element<'a, Message> = if state.compact_layout {
        scrollable(
            column![
                container(left_pane)
                    .width(Length::Fill)
                    .height(Length::Fixed(if state.compact_height {
                        220.0
                    } else {
                        340.0
                    })),
                right_pane,
            ]
            .spacing(12)
            .width(Length::Fill),
        )
        .id(Id::new("detail-metadata-scroll"))
        .style(slim_scrollable_style())
        .height(Length::Fill)
        .into()
    } else {
        row![
            container(left_pane)
                .width(Length::FillPortion(3))
                .height(Length::Fill),
            container(
                scrollable(right_pane)
                    .id(Id::new("detail-metadata-scroll"))
                    .style(slim_scrollable_style())
                    .height(Length::Fill),
            )
            .width(Length::Fixed(340.0))
            .height(Length::Fill),
        ]
        .spacing(16)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    };

    ViewFrame::reflow(
        state.compact_layout,
        column![
            below(top_bar.into()),
            offline,
            error,
            ViewFrame::collapsed(
                state.metadata_error.is_some() && state.wallpaper.is_none(),
                body
            ),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into(),
        reflow_widget_state,
    )
    .into()
}

/// Reparent the live Iced trees when the metadata viewport starts or stops
/// enclosing the preview. Container forwards its child's tree unchanged.
fn reflow_widget_state(root: &mut Tree, compact: bool) {
    let (toolbar, rest) = root.children.split_first_mut().expect("detail toolbar");
    let body = &mut rest[2].children[0];
    let mut viewport = std::mem::replace(body, Tree::empty());

    if compact {
        // Wide: Row(Preview, Scroll(Metadata)).
        let [preview, mut scroll]: [Tree; 2] =
            viewport.children.try_into().expect("wide detail panes");
        let mut metadata = scroll.children.pop().expect("wide metadata pane");
        let save = match metadata.children[0].children.as_mut_slice() {
            [actions, _, _] => {
                // The first metadata card contains Row(Save, More like this).
                let primary = &mut actions.children[0];
                let more_like = primary.children.pop().expect("More like this action");
                let save = std::mem::replace(primary, more_like);
                save.children.into_iter().next().expect("Save action")
            }
            _ => Tree::empty(),
        };
        toolbar.children.insert(3, save);
        scroll.children.push(Tree {
            children: vec![preview, metadata],
            ..Tree::empty()
        });
        *body = scroll;
    } else {
        // Compact: Scroll(Column(Preview, Metadata)).
        let stack = viewport.children.pop().expect("compact detail stack");
        let [preview, mut metadata]: [Tree; 2] =
            stack.children.try_into().expect("compact detail panes");
        let save = toolbar.children.remove(3);
        if let [actions, _, _] = metadata.children[0].children.as_mut_slice() {
            let primary = &mut actions.children[0];
            let more_like = std::mem::replace(primary, Tree::empty());
            primary.children = vec![save, more_like];
        }
        viewport.children.push(metadata);
        body.children = vec![preview, viewport];
    }
}

fn build_preview_pane<'a>(state: &DetailViewState<'a>) -> Element<'a, Message> {
    let stage_backdrop: Element<'a, Message> = if let Some(blur_handle) = state.blurred_backdrop {
        stack![
            iced_image(blur_handle.clone())
                .width(Length::Fill)
                .height(Length::Fill)
                .border_radius(14.0)
                .content_fit(ContentFit::Cover),
            container(Space::new().width(Length::Fill).height(Length::Fill)).style(|_| {
                container::Style {
                    background: Some(Background::Color(Color::from_rgba(0.03, 0.04, 0.07, 0.56))),
                    border: Border {
                        radius: 14.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }
            }),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    } else if let Some(wp) = state.wallpaper {
        let colors = palette_colors_from_hex(&wp.colors);
        stack![
            aurora_box(colors, 14.0, 0.28, 0.1, state.solid_fallback),
            container(Space::new().width(Length::Fill).height(Length::Fill)).style(|_| {
                container::Style {
                    background: Some(Background::Color(Color::from_rgba(0.03, 0.04, 0.07, 0.45))),
                    border: Border {
                        radius: 14.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }
            }),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    } else {
        container(Space::new().width(Length::Fill).height(Length::Fill))
            .style(|_| container::Style {
                background: Some(Background::Color(palette::CANVAS)),
                border: Border {
                    radius: 14.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .into()
    };

    let foreground: Element<'a, Message> = match state.preview {
        DetailPreviewView::Loading { fallback_used } => container(
            text(if state.metadata_loading && !state.has_full_metadata {
                "Loading wallpaper details…"
            } else if fallback_used {
                "Loading thumbnail fallback (original exceeds preview budget)…"
            } else {
                "Loading full preview…"
            })
            .size(14)
            .color(palette::TEXT_SECONDARY),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into(),
        DetailPreviewView::Loaded {
            handle,
            stale,
            fallback_used,
        } => {
            let main_img: Element<'a, Message> = if state.actual_pixels
                && let Some((px_w, px_h)) = actual_pixel_size(handle, state.device_pixel_ratio)
            {
                // Sized from the *decoded* image (so a thumbnail fallback is never stretched to
                // the original's dimensions) and corrected for UI and Windows DPI scaling.
                scrollable(
                    iced_image(handle.clone())
                        .width(Length::Fixed(px_w))
                        .height(Length::Fixed(px_h))
                        .content_fit(ContentFit::Fill),
                )
                .id(Id::new("detail-preview-scroll"))
                .direction(scrollable::Direction::Both {
                    vertical: Default::default(),
                    horizontal: Default::default(),
                })
                .style(slim_scrollable_style())
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
            } else {
                iced_image(handle.clone())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .content_fit(ContentFit::Contain)
                    .into()
            };

            if stale || fallback_used || state.actual_pixels {
                let mut badges = column![].spacing(6);
                if stale {
                    badges = badges.push(badge_chip("Cached", palette::WARNING));
                }
                if fallback_used {
                    badges = badges.push(badge_chip(
                        "Thumbnail fallback (original exceeds preview budget)",
                        palette::ACCENT,
                    ));
                }
                if state.actual_pixels {
                    badges = badges.push(badge_chip(
                        if fallback_used {
                            "1:1 of thumbnail fallback (original too large to preview)"
                        } else {
                            "1:1 Actual Pixels"
                        },
                        palette::SUCCESS,
                    ));
                }
                stack![main_img, container(badges).padding(12)]
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
            } else {
                main_img
            }
        }
        DetailPreviewView::Failed { message } => container(
            column![
                icon(Icon::WifiOff, 24.0, palette::ERROR_TEXT),
                text("Preview could not be loaded")
                    .size(15)
                    .font(FONT_SEMIBOLD)
                    .color(palette::ERROR_TEXT),
                text(message).size(12).color(palette::TEXT_SECONDARY),
                focusable_button(
                    Id::new("detail-preview-retry"),
                    button(text("Retry preview").size(13).font(FONT_MEDIUM))
                        .padding([7, 14])
                        .style(secondary_button_style()),
                    Some(Message::DetailRetryPreview),
                ),
            ]
            .spacing(10)
            .align_x(Alignment::Center),
        )
        .padding(20)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into(),
    };

    let stage = container(
        stack![stage_backdrop, container(foreground).padding(10)]
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(|_| container::Style {
        border: Border {
            radius: 14.0.into(),
            width: 1.0,
            color: palette::BORDER_SUBTLE,
        },
        ..Default::default()
    });

    let mut pane = column![stage].spacing(10).height(Length::Fill);

    if let Some(wallpaper) = state.wallpaper
        && !wallpaper.colors.is_empty()
    {
        let mut swatches = row![
            text("Color Studio")
                .size(12)
                .font(FONT_SEMIBOLD)
                .color(palette::TEXT_SECONDARY)
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        for (idx, hex) in wallpaper.colors.iter().enumerate() {
            let swatch_color = parse_hex_color(hex).unwrap_or(palette::MUTED);
            let normalized = hex.trim().trim_start_matches('#').to_string();
            let box_el =
                container(Space::new().width(16).height(16)).style(move |_| container::Style {
                    background: Some(Background::Color(swatch_color)),
                    border: Border {
                        radius: 5.0.into(),
                        width: 1.0,
                        color: Color::from_rgba(1.0, 1.0, 1.0, 0.28),
                    },
                    ..Default::default()
                });
            let chip = focusable_button_with_radius(
                Id::from(format!("detail-color-{idx}")),
                button(
                    row![
                        box_el,
                        text(hex.as_str())
                            .size(11)
                            .font(FONT_MONO)
                            .color(palette::TEXT_SECONDARY),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([4, 8])
                .style(pill_button_style(false)),
                Some(Message::DetailSearchColor(normalized)),
                8.0,
            );
            swatches = swatches.push(
                tooltip(
                    chip,
                    text("Search wallpapers matching this color").size(11),
                    tooltip::Position::Top,
                )
                .style(tooltip_style()),
            );
        }
        pane = pane.push(
            container(swatches.wrap().vertical_spacing(6))
                .padding([8, 12])
                .width(Length::Fill)
                .style(bento_card_style()),
        );
    }

    pane.into()
}

fn badge_chip<'a>(label: &'a str, border_color: Color) -> Element<'a, Message> {
    container(text(label).size(11).font(FONT_MEDIUM).color(border_color))
        .padding([4, 9])
        .style(badge_chip_style(border_color))
        .into()
}

fn build_sidebar_pane<'a>(state: &DetailViewState<'a>) -> Element<'a, Message> {
    let summary: Element<'_, Message> = if let Some(wallpaper) = state.wallpaper {
        column![
            build_actions_card(state, wallpaper),
            build_metadata_card(wallpaper),
            build_tags_card(state, wallpaper),
        ]
        .spacing(12)
        .into()
    } else if state.metadata_loading {
        container(
            text("Loading wallpaper details?")
                .size(13)
                .color(palette::TEXT_SECONDARY),
        )
        .padding(16)
        .width(Length::Fill)
        .style(bento_card_style())
        .into()
    } else {
        Space::new().into()
    };
    let gap = if state.wallpaper.is_some() || state.metadata_loading {
        12.0
    } else {
        0.0
    };

    column![summary, build_handoffs_card(state.web_tools_expanded)]
        .spacing(gap)
        .width(Length::Fill)
        .into()
}

fn build_actions_card<'a>(
    state: &DetailViewState<'a>,
    wallpaper: &'a Wallpaper,
) -> Element<'a, Message> {
    let busy_downloading = matches!(
        state.download,
        DetailDownloadView::PickingLocation | DetailDownloadView::Downloading { .. }
    );
    let can_download = state.has_full_metadata && !busy_downloading;

    let mut download_btn = button(
        row![
            icon(
                Icon::Download,
                13.0,
                if can_download {
                    palette::CANVAS
                } else {
                    palette::TEXT_SECONDARY
                }
            ),
            text(match state.download {
                DetailDownloadView::PickingLocation => "Choosing location…",
                DetailDownloadView::Downloading { .. } => "Saving…",
                _ => "Save original",
            })
            .size(13)
            .font(FONT_SEMIBOLD),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([8, 14])
    .style(primary_button_style());
    if can_download {
        download_btn = download_btn.on_press(Message::DetailDownloadOriginal);
    }

    let more_like_btn = focusable_button_with_radius(
        Id::new("detail-more-like-this"),
        button(
            row![
                icon(Icon::Sparkles, 12.0, palette::TEXT_PRIMARY),
                text("More like this").size(12).font(FONT_MEDIUM),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([8, 12])
        .style(secondary_button_style()),
        Some(Message::DetailMoreLikeThis(wallpaper.id.clone())),
        9.0,
    );

    let primary_actions: Element<'a, Message> = if state.compact_layout {
        more_like_btn
    } else {
        row![
            FocusRing::new(state.save_focus_id.clone(), download_btn)
                .on_activate_maybe(can_download.then_some(Message::DetailDownloadOriginal)),
            more_like_btn,
        ]
        .spacing(8)
        .wrap()
        .vertical_spacing(8)
        .into()
    };

    let mut col = column![primary_actions].spacing(10);

    if let Some(default_name) = &state.default_filename {
        col = col.push(
            text(format!("Filename: {default_name}"))
                .size(11)
                .font(FONT_MONO)
                .color(palette::TEXT_SECONDARY),
        );
    }

    match state.download {
        DetailDownloadView::Idle => {}
        DetailDownloadView::PickingLocation => {
            col = col.push(
                text("Waiting for native save dialog…")
                    .size(12)
                    .color(palette::TEXT_SECONDARY),
            );
        }
        DetailDownloadView::Downloading {
            target,
            bytes_written,
            total_bytes,
        } => {
            let (progress_text, ratio) = match total_bytes {
                Some(total) if total > 0 => (
                    format!(
                        "Saving to {}: {} / {}",
                        target.display(),
                        format_file_size(bytes_written),
                        format_file_size(total)
                    ),
                    (bytes_written as f32 / total as f32).clamp(0.0, 1.0),
                ),
                _ => (
                    format!(
                        "Saving to {}: {}",
                        target.display(),
                        format_file_size(bytes_written)
                    ),
                    0.35,
                ),
            };
            col = col.push(
                column![
                    progress_bar(0.0..=1.0, ratio)
                        .girth(6.0)
                        .style(apple_progress_style()),
                    row![
                        text(progress_text)
                            .size(11)
                            .font(FONT_MONO)
                            .color(palette::TEXT_SECONDARY)
                            .width(Length::Fill),
                        focusable_button(
                            Id::new("detail-cancel-download"),
                            button(text("Cancel").size(11).font(FONT_MEDIUM))
                                .padding([4, 10])
                                .style(secondary_button_style()),
                            Some(Message::DetailCancelDownload),
                        ),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                ]
                .spacing(6),
            );
        }
        DetailDownloadView::Saved {
            path,
            bytes_written,
            collision_renamed,
        } => {
            let msg = if collision_renamed {
                format!(
                    "Saved {} to {} (renamed to avoid overwrite)",
                    format_file_size(bytes_written),
                    path.display()
                )
            } else {
                format!(
                    "Saved {} to {}",
                    format_file_size(bytes_written),
                    path.display()
                )
            };
            col = col.push(
                row![
                    icon(Icon::Check, 13.0, palette::SUCCESS),
                    text(msg).size(12).color(palette::SUCCESS),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        }
        DetailDownloadView::Failed { message, part_path } => {
            col = col.push(text(message).size(12).color(palette::ERROR_TEXT));
            if let Some(part) = part_path {
                col = col.push(
                    text(format!("Partial file kept at: {}", part.display()))
                        .size(11)
                        .font(FONT_MONO)
                        .color(palette::TEXT_SECONDARY),
                );
            }
        }
    }

    let mut copy_row = row![
        focusable_button_with_radius(
            Id::new("detail-copy-page"),
            button(
                row![
                    icon(Icon::Copy, 11.0, palette::TEXT_PRIMARY),
                    text("Copy Page").size(11).font(FONT_MEDIUM),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([5, 10])
            .style(pill_button_style(false)),
            Some(Message::DetailCopyLink {
                target: DetailCopyTarget::Page,
                url: wallpaper.url.clone(),
            }),
            8.0,
        ),
        focusable_button_with_radius(
            Id::new("detail-copy-original"),
            button(
                row![
                    icon(Icon::Copy, 11.0, palette::TEXT_PRIMARY),
                    text("Copy Direct").size(11).font(FONT_MEDIUM),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([5, 10])
            .style(pill_button_style(false)),
            Some(Message::DetailCopyLink {
                target: DetailCopyTarget::Original,
                url: wallpaper.path.clone(),
            }),
            8.0,
        ),
    ]
    .spacing(6);

    if let Some(short) = wallpaper.short_url.as_deref().filter(|s| !s.is_empty()) {
        copy_row = copy_row.push(focusable_button_with_radius(
            Id::new("detail-copy-short"),
            button(
                row![
                    icon(Icon::Copy, 11.0, palette::TEXT_PRIMARY),
                    text("Copy Short").size(11).font(FONT_MEDIUM),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([5, 10])
            .style(pill_button_style(false)),
            Some(Message::DetailCopyLink {
                target: DetailCopyTarget::Short,
                url: short.to_string(),
            }),
            8.0,
        ));
    }

    col = col.push(copy_row.wrap().vertical_spacing(6));
    if let Some(feedback) = state.copy_feedback {
        col = col.push(text(feedback).size(12).color(palette::SUCCESS));
    }

    col = col.push(handoff_disclosure_row(
        Id::new("detail-favorite-handoff"),
        "Favorites (web only)",
        CollectionUnsupportedAction::FavoriteToggle.explanation(),
        CollectionUnsupportedAction::FavoriteToggle.label(),
        Message::DetailOpenFavoriteHandOff,
    ));

    container(col)
        .padding(14)
        .width(Length::Fill)
        .style(bento_card_style())
        .into()
}

fn build_metadata_card<'a>(wallpaper: &'a Wallpaper) -> Element<'a, Message> {
    let (purity_text, purity_color) = purity_label(wallpaper.purity);
    let uploader_row: Element<'a, Message> = match &wallpaper.uploader {
        Some(uploader) => {
            let mut r = row![
                text("Uploader").size(12).color(palette::TEXT_SECONDARY),
                focusable_button_with_radius(
                    Id::new("detail-uploader"),
                    button(
                        text(format!("@{}", uploader.username))
                            .size(12)
                            .font(FONT_MEDIUM),
                    )
                    .padding([3, 8])
                    .style(pill_button_style(false)),
                    Some(Message::DetailSelectUploader(uploader.username.clone())),
                    7.0,
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            if !uploader.group.is_empty() {
                r = r.push(
                    text(format!("({})", uploader.group))
                        .size(11)
                        .color(palette::TEXT_SECONDARY),
                );
            }
            r.wrap().vertical_spacing(4).into()
        }
        None => text("Uploader: Unknown")
            .size(12)
            .color(palette::TEXT_SECONDARY)
            .into(),
    };
    let source_line = if wallpaper.source.trim().is_empty() {
        "None".to_string()
    } else {
        wallpaper.source.clone()
    };

    let dims_value = if wallpaper.ratio.is_empty() {
        format!("{}×{}", wallpaper.dimension_x, wallpaper.dimension_y)
    } else {
        format!(
            "{}×{} · {}",
            wallpaper.dimension_x, wallpaper.dimension_y, wallpaper.ratio
        )
    };
    let short_ext = wallpaper
        .file_type
        .split('/')
        .next_back()
        .unwrap_or(&wallpaper.file_type)
        .to_ascii_uppercase();
    let file_value = format!("{} · {}", format_file_size(wallpaper.file_size), short_ext);

    let bento_stats = column![
        row![
            bento_stat_tile("Resolution", dims_value, true),
            bento_stat_tile("File", file_value, true),
        ]
        .spacing(8),
        row![
            bento_stat_tile("Views", wallpaper.views.to_string(), true),
            bento_stat_tile("Favorites", wallpaper.favorites.to_string(), true),
        ]
        .spacing(8),
    ]
    .spacing(8);

    container(
        column![
            row![
                text("Details")
                    .size(14)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_PRIMARY)
                    .width(Length::Fill),
                container(
                    text(purity_text)
                        .size(11)
                        .font(FONT_SEMIBOLD)
                        .color(purity_color)
                )
                .padding([2, 8])
                .style(badge_chip_style(purity_color)),
                text(category_label(wallpaper.category))
                    .size(12)
                    .font(FONT_MEDIUM)
                    .color(palette::TEXT_SECONDARY),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            bento_stats,
            text(format!("Created {}", wallpaper.created_at))
                .size(12)
                .font(FONT_MONO)
                .color(palette::TEXT_SECONDARY),
            uploader_row,
            text(format!("Source: {source_line}"))
                .size(12)
                .color(palette::TEXT_SECONDARY),
        ]
        .spacing(8),
    )
    .padding(14)
    .width(Length::Fill)
    .style(bento_card_style())
    .into()
}

fn build_tags_card<'a>(
    state: &DetailViewState<'a>,
    wallpaper: &'a Wallpaper,
) -> Element<'a, Message> {
    let mut col = column![
        text("Tags")
            .size(14)
            .font(FONT_SEMIBOLD)
            .color(palette::TEXT_PRIMARY)
    ]
    .spacing(8);

    if wallpaper.tags.is_empty() {
        let msg = if state.metadata_loading && !state.has_full_metadata {
            "Loading tags…"
        } else {
            "No tags listed."
        };
        col = col.push(text(msg).size(12).color(palette::TEXT_SECONDARY));
    } else {
        let tags_row = wallpaper
            .tags
            .iter()
            .fold(row![].spacing(6), |r, tag| {
                r.push(focusable_button_with_radius(
                    Id::from(format!("detail-tag-{}", tag.id)),
                    button(
                        text(format!("#{}", tag.name.as_str()))
                            .size(11)
                            .font(FONT_MEDIUM),
                    )
                    .padding([4, 9])
                    .style(pill_button_style(false)),
                    Some(Message::DetailSelectTag {
                        id: tag.id,
                        name: tag.name.clone(),
                    }),
                    8.0,
                ))
            })
            .wrap()
            .vertical_spacing(6);
        col = col.push(tags_row);
    }

    col = col.push(handoff_disclosure_row(
        Id::new("detail-tag-moderation-handoff"),
        "Tag moderation (web only)",
        ProfileTagUnsupportedAction::TagModeration.explanation(),
        ProfileTagUnsupportedAction::TagModeration.label(),
        Message::DetailOpenTagModerationHandOff,
    ));

    container(col)
        .padding(14)
        .width(Length::Fill)
        .style(bento_card_style())
        .into()
}

fn build_handoffs_card<'a>(expanded: bool) -> Element<'a, Message> {
    let mut col = column![
        row![
            text("Continue on wallhaven.cc")
                .size(14)
                .font(FONT_SEMIBOLD)
                .color(palette::TEXT_PRIMARY)
                .width(Length::Fill),
            toolbar_pill_button(
                Id::new("detail-web-tools-toggle"),
                Icon::ExternalLink,
                if expanded { "Hide" } else { "Show" },
                expanded,
                Some(Message::DetailToggleWebTools),
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(10);

    if expanded {
        for action in DetailUnsupportedAction::ALL {
            let focus_id = match action {
                DetailUnsupportedAction::CropAndScale => Id::new("detail-handoff-crop"),
                DetailUnsupportedAction::ImageSimilar => Id::new("detail-handoff-similar"),
            };
            col = col.push(handoff_disclosure_row(
                focus_id,
                action.title(),
                action.explanation(),
                action.label(),
                Message::DetailOpenHandOff(action),
            ));
        }
    }

    container(col)
        .padding(14)
        .width(Length::Fill)
        .style(bento_card_style())
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_size_formatting_covers_b_kb_mb_and_gb() {
        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(524_288), "524.3 KB");
        assert_eq!(format_file_size(2_500_000), "2.5 MB");
        assert_eq!(format_file_size(1_500_000_000), "1.50 GB");
    }

    #[test]
    fn hex_color_parser_handles_valid_and_invalid_values() {
        assert_eq!(
            parse_hex_color("#f37316"),
            Some(Color::from_rgb8(0xf3, 0x73, 0x16))
        );
        assert_eq!(
            parse_hex_color("1e1c1a"),
            Some(Color::from_rgb8(0x1e, 0x1c, 0x1a))
        );
        assert_eq!(parse_hex_color("#xyz"), None);
        assert_eq!(parse_hex_color("12345"), None);
    }
}
