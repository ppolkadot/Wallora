use iced::widget::{
    Id, Space, button, column, container, image as iced_image, row, rule, scrollable, stack, text,
    tooltip,
};
use iced::{Alignment, Border, Color, ContentFit, Element, Length};
use wallora_core::domain::{Category, Purity, Wallpaper};

use crate::icons::{Icon, icon};
use crate::message::{DetailCopyTarget, Message};
use crate::theme::{
    FONT_MEDIUM, FONT_MONO, FONT_SEMIBOLD, SurfaceAppearance, badge_chip_style, bento_card_style,
    inspector_style, palette, pill_button_style, primary_button_style, secondary_button_style,
    slim_scrollable_style, subtle_rule_style, tooltip_style,
};
use crate::views::detail::{format_file_size, parse_hex_color};
use crate::widgets::apple_chrome::{bento_stat_tile, keycap_badge, toolbar_icon_button};
use crate::widgets::aurora_shader::{aurora_box, palette_colors_from_hex};
use crate::widgets::focus::focusable_button_with_radius;
use crate::widgets::gallery_grid::INSPECTOR_WIDTH;
use crate::widgets::thumbnail::ThumbnailViewState;

pub struct InspectorViewState<'a> {
    pub wallpaper: Option<&'a Wallpaper>,
    pub thumb: ThumbnailViewState<'a>,
    /// Set when the full-metadata fetch for this wallpaper failed.
    pub metadata_error: Option<&'a str>,
    pub metadata_loading: bool,
    pub has_full_metadata: bool,
    pub download_busy: bool,
    pub solid_fallback: bool,
    pub appearance: SurfaceAppearance,
}

fn purity_display(purity: Purity) -> (&'static str, Color) {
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

pub fn view<'a>(state: InspectorViewState<'a>) -> Element<'a, Message> {
    let header = row![
        icon(Icon::InspectorRight, 14.0, palette::TEXT_SECONDARY),
        text("Inspector")
            .size(14)
            .font(FONT_SEMIBOLD)
            .color(palette::TEXT_PRIMARY)
            .width(Length::Fill),
        toolbar_icon_button(
            Id::new("inspector-close"),
            Icon::Close,
            "Close Inspector (I)",
            false,
            Some(Message::ToggleInspector),
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let Some(wp) = state.wallpaper else {
        let empty = container(
            column![
                icon(Icon::InspectorRight, 26.0, palette::TEXT_SECONDARY),
                text("No wallpaper selected")
                    .size(14)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_PRIMARY),
                text("Click or arrow to any tile to inspect metadata, palette swatches, tags, and quick actions.")
                    .size(12)
                    .color(palette::TEXT_SECONDARY),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .padding(20)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill);

        return dock(
            container(
                column![
                    header,
                    rule::horizontal(1).style(subtle_rule_style()),
                    empty
                ]
                .spacing(10),
            )
            .padding([12, 14])
            .width(Length::Fixed(INSPECTOR_PANEL_WIDTH))
            .height(Length::Fill)
            .style(inspector_style(state.appearance)),
        );
    };

    let colors = palette_colors_from_hex(&wp.colors);
    let preview_visual: Element<'a, Message> = match state.thumb {
        ThumbnailViewState::Loaded { handle, .. } => iced_image(handle.clone())
            .width(Length::Fill)
            .height(Length::Fill)
            .content_fit(ContentFit::Cover)
            .border_radius(10.0)
            .into(),
        _ => aurora_box(colors, 10.0, 0.9, 0.15, state.solid_fallback),
    };

    let (purity_text, purity_color) = purity_display(wp.purity);
    let preview_badge = container(
        row![
            container(
                text(purity_text)
                    .size(10)
                    .font(FONT_SEMIBOLD)
                    .color(purity_color)
            )
            .padding([2, 7])
            .style(badge_chip_style(purity_color)),
            container(
                text(format!("#{}", wp.id.as_str()))
                    .size(10)
                    .font(FONT_MONO)
                    .color(palette::TEXT_PRIMARY),
            )
            .padding([2, 7])
            .style(badge_chip_style(palette::BORDER_SUBTLE)),
        ]
        .spacing(6),
    )
    .padding(8);

    let preview_card = container(
        stack![preview_visual, preview_badge]
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fixed(172.0))
    .style(|_| container::Style {
        background: Some(palette::CANVAS.into()),
        border: Border {
            radius: 10.0.into(),
            width: 1.0,
            color: palette::BORDER_SUBTLE,
        },
        ..Default::default()
    });

    let can_save = (state.has_full_metadata || !wp.path.is_empty()) && !state.download_busy;
    let save_btn = focusable_button_with_radius(
        Id::new("inspector-save"),
        button(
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
                text(if state.download_busy {
                    "Saving…"
                } else {
                    "Save original"
                })
                .size(12)
                .font(FONT_SEMIBOLD),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 12])
        .width(Length::Fill)
        .style(primary_button_style()),
        can_save.then_some(Message::DetailDownloadOriginal),
        9.0,
    );

    let quick_look_btn = focusable_button_with_radius(
        Id::new("inspector-quick-look"),
        button(
            row![
                icon(Icon::ActualSize, 13.0, palette::TEXT_PRIMARY),
                text("Quick Look").size(12).font(FONT_MEDIUM),
                keycap_badge("Space"),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([6, 10])
        .width(Length::Fill)
        .style(secondary_button_style()),
        Some(Message::GalleryOpenQuickLook),
        9.0,
    );

    let secondary_actions = row![
        focusable_button_with_radius(
            Id::new("inspector-more-like"),
            button(text("More like this").size(12).font(FONT_MEDIUM))
                .padding([5, 10])
                .style(pill_button_style(false)),
            Some(Message::DetailMoreLikeThis(wp.id.clone())),
            8.0,
        ),
        focusable_button_with_radius(
            Id::new("inspector-copy-page"),
            button(
                row![
                    icon(Icon::Copy, 11.0, palette::TEXT_PRIMARY),
                    text("Copy Link").size(12).font(FONT_MEDIUM),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([5, 10])
            .style(pill_button_style(false)),
            Some(Message::DetailCopyLink {
                target: DetailCopyTarget::Page,
                url: wp.url.clone(),
            }),
            8.0,
        ),
    ]
    .spacing(6)
    .wrap()
    .vertical_spacing(6);

    let dims_value = if wp.ratio.is_empty() {
        format!("{}×{}", wp.dimension_x, wp.dimension_y)
    } else {
        format!("{}×{} · {}", wp.dimension_x, wp.dimension_y, wp.ratio)
    };
    let short_ext = wp
        .file_type
        .split('/')
        .next_back()
        .unwrap_or(&wp.file_type)
        .to_ascii_uppercase();
    let file_value = format!("{} · {}", format_file_size(wp.file_size), short_ext);

    let bento_stats = column![
        row![
            bento_stat_tile("Resolution", dims_value, true),
            bento_stat_tile("File", file_value, true),
        ]
        .spacing(8),
        row![
            bento_stat_tile("Views", wp.views.to_string(), true),
            bento_stat_tile("Favorites", wp.favorites.to_string(), true),
        ]
        .spacing(8),
    ]
    .spacing(8);

    let mut content = column![
        preview_card,
        column![save_btn, quick_look_btn, secondary_actions].spacing(7),
        bento_stats,
    ]
    .spacing(12);

    if !wp.colors.is_empty() {
        let mut palette_row = row![].spacing(6);
        for (idx, hex) in wp.colors.iter().enumerate() {
            let swatch_color = parse_hex_color(hex).unwrap_or(palette::SURFACE_RAISED);
            let normalized = hex.trim().trim_start_matches('#').to_string();
            let chip = focusable_button_with_radius(
                Id::from(format!("inspector-color-{idx}")),
                button(
                    row![
                        container(Space::new().width(14).height(14)).style(move |_| {
                            container::Style {
                                background: Some(swatch_color.into()),
                                border: Border {
                                    color: Color::from_rgba(1.0, 1.0, 1.0, 0.25),
                                    width: 1.0,
                                    radius: 4.0.into(),
                                },
                                ..Default::default()
                            }
                        }),
                        text(hex.as_str())
                            .size(12)
                            .font(FONT_MONO)
                            .color(palette::TEXT_SECONDARY),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                )
                .padding([5, 8])
                .style(pill_button_style(false)),
                Some(Message::DetailSearchColor(normalized)),
                7.0,
            );
            palette_row = palette_row.push(
                tooltip(
                    chip,
                    text("Filter gallery by this color").size(11),
                    tooltip::Position::Top,
                )
                .style(tooltip_style()),
            );
        }

        content = content.push(
            container(
                column![
                    text("Color Palette")
                        .size(12)
                        .font(FONT_SEMIBOLD)
                        .color(palette::TEXT_PRIMARY),
                    palette_row.wrap().vertical_spacing(6),
                ]
                .spacing(8),
            )
            .padding(11)
            .width(Length::Fill)
            .style(bento_card_style()),
        );
    }

    let uploader_el: Element<'a, Message> = match &wp.uploader {
        Some(uploader) => focusable_button_with_radius(
            Id::new("inspector-uploader"),
            button(
                text(format!("@{}", uploader.username))
                    .size(12)
                    .font(FONT_MEDIUM),
            )
            .padding([5, 8])
            .style(pill_button_style(false)),
            Some(Message::DetailSelectUploader(uploader.username.clone())),
            7.0,
        ),
        None => text(if state.metadata_loading && !state.has_full_metadata {
            "Fetching uploader…"
        } else {
            "Unknown"
        })
        .size(12)
        .color(palette::TEXT_SECONDARY)
        .into(),
    };

    let info_card = container(
        column![
            row![
                text("Category")
                    .size(12)
                    .color(palette::TEXT_SECONDARY)
                    .width(Length::Fill),
                text(category_label(wp.category))
                    .size(12)
                    .font(FONT_MEDIUM)
                    .color(palette::TEXT_PRIMARY),
            ]
            .align_y(Alignment::Center),
            row![
                text("Uploader")
                    .size(12)
                    .color(palette::TEXT_SECONDARY)
                    .width(Length::Fill),
                uploader_el,
            ]
            .align_y(Alignment::Center),
            row![
                text("Created")
                    .size(12)
                    .color(palette::TEXT_SECONDARY)
                    .width(Length::Fill),
                text(wp.created_at.as_str())
                    .size(11)
                    .font(FONT_MONO)
                    .color(palette::TEXT_SECONDARY),
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(7),
    )
    .padding(11)
    .width(Length::Fill)
    .style(bento_card_style());
    content = content.push(info_card);

    let tags_body: Element<'a, Message> = if !wp.tags.is_empty() {
        wp.tags
            .iter()
            .fold(row![].spacing(5), |r, tag| {
                r.push(focusable_button_with_radius(
                    Id::from(format!("inspector-tag-{}", tag.id)),
                    button(text(format!("#{}", tag.name)).size(12).font(FONT_MEDIUM))
                        .padding([5, 8])
                        .style(pill_button_style(false)),
                    Some(Message::DetailSelectTag {
                        id: tag.id,
                        name: tag.name.clone(),
                    }),
                    7.0,
                ))
            })
            .wrap()
            .vertical_spacing(5)
            .into()
    } else if let Some(error) = state.metadata_error {
        // Metadata failed to load: say so (with Retry) rather than claiming there are no tags.
        column![
            text("Couldn't load full details.")
                .size(12)
                .font(FONT_MEDIUM)
                .color(palette::ERROR_TEXT),
            text(error).size(11).color(palette::TEXT_SECONDARY),
            focusable_button_with_radius(
                Id::new("inspector-retry-metadata"),
                button(text("Retry").size(12).font(FONT_MEDIUM))
                    .padding([5, 12])
                    .style(secondary_button_style()),
                Some(Message::InspectorRetryMetadata),
                7.0,
            ),
        ]
        .spacing(6)
        .into()
    } else if state.metadata_loading && !state.has_full_metadata {
        text("Fetching tags…")
            .size(12)
            .color(palette::TEXT_SECONDARY)
            .into()
    } else if state.has_full_metadata {
        text("No tags attached.")
            .size(12)
            .color(palette::TEXT_SECONDARY)
            .into()
    } else {
        text("Tags appear once details load.")
            .size(12)
            .color(palette::TEXT_SECONDARY)
            .into()
    };

    content = content.push(
        container(
            column![
                text("Tags")
                    .size(12)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_PRIMARY),
                tags_body,
            ]
            .spacing(8),
        )
        .padding(11)
        .width(Length::Fill)
        .style(bento_card_style()),
    );

    dock(
        container(
            column![
                header,
                rule::horizontal(1).style(subtle_rule_style()),
                scrollable(content)
                    .id(Id::new("inspector-scroll"))
                    // Reserve a gutter so the scrollbar never paints over full-width buttons,
                    // stat cards, or end-aligned values.
                    .direction(scrollable::Direction::Vertical(
                        scrollable::Scrollbar::new()
                            .width(INSPECTOR_SCROLLBAR_WIDTH)
                            .scroller_width(INSPECTOR_SCROLLBAR_WIDTH)
                            .spacing(INSPECTOR_SCROLLBAR_GAP),
                    ))
                    .style(slim_scrollable_style())
                    .height(Length::Fill),
            ]
            .spacing(10),
        )
        .padding([12, 14])
        .width(Length::Fixed(INSPECTOR_PANEL_WIDTH))
        .height(Length::Fill)
        .style(inspector_style(state.appearance)),
    )
}

/// Visible panel width; the dock margin keeps the total within [`INSPECTOR_WIDTH`] + 16 px,
/// which the gallery layout already reserves.
const INSPECTOR_PANEL_WIDTH: f32 = INSPECTOR_WIDTH;
pub(crate) const INSPECTOR_SCROLLBAR_WIDTH: f32 = 5.0;
pub(crate) const INSPECTOR_SCROLLBAR_GAP: f32 = 6.0;
/// Space between the docked panel and the toolbar above, the window edge on the right, and the
/// window bottom, so the panel never sits flush against (or clipped by) the client edge.
pub const INSPECTOR_DOCK_MARGIN_TOP: f32 = 8.0;
pub const INSPECTOR_DOCK_MARGIN_RIGHT: f32 = 10.0;
pub const INSPECTOR_DOCK_MARGIN_BOTTOM: f32 = 10.0;

fn dock<'a>(panel: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(panel)
        .padding(iced::Padding {
            top: INSPECTOR_DOCK_MARGIN_TOP,
            right: INSPECTOR_DOCK_MARGIN_RIGHT,
            bottom: INSPECTOR_DOCK_MARGIN_BOTTOM,
            left: 0.0,
        })
        .height(Length::Fill)
        .into()
}
