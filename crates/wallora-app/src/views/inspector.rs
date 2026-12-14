use iced::widget::{
    Id, Space, button, column, container, image as iced_image, row, rule, scrollable, text, tooltip,
};
use iced::{Alignment, Border, Color, ContentFit, Element, Length};
use wallora_core::domain::{Category, Purity, Wallpaper};

use crate::icons::{Icon, icon};
use crate::message::{DetailCopyTarget, Message};
use crate::theme::{
    FONT_SEMIBOLD, glass, palette, pill_button_style, primary_button_style, secondary_button_style,
    slim_scrollable_style, subtle_rule_style, tooltip_style,
};
use crate::views::detail::{
    DetailDownloadView, format_file_size, parse_hex_color, wallpaper_facts,
};
use crate::widgets::apple_chrome::{button_glyph, keycap_badge, toolbar_icon_button};
use crate::widgets::aurora_shader::{aurora_box, palette_colors_from_hex};
use crate::widgets::focus::focusable_button_with_radius;
use crate::widgets::gallery_grid::INSPECTOR_WIDTH;
use crate::widgets::glass_shader::{GlassCtx, glass_panel};
use crate::widgets::scroll_chain::smooth;
use crate::widgets::thumbnail::ThumbnailViewState;

pub struct InspectorViewState<'a> {
    pub wallpaper: Option<&'a Wallpaper>,
    pub thumb: ThumbnailViewState<'a>,
    /// Set when the full-metadata fetch for this wallpaper failed.
    pub metadata_error: Option<&'a str>,
    pub metadata_loading: bool,
    pub has_full_metadata: bool,
    pub download: DetailDownloadView<'a>,
    pub solid_fallback: bool,
    pub glass: GlassCtx,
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
                text("Select a wallpaper with the mouse or arrow keys to see its details.")
                    .size(12)
                    .font(FONT_SEMIBOLD)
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

        return dock(inspector_panel(
            column![
                header,
                rule::horizontal(1).style(subtle_rule_style()),
                empty
            ]
            .spacing(10),
            state.glass,
        ));
    };

    let preview_note = match &state.thumb {
        ThumbnailViewState::Loaded { stale: true, .. } => {
            Some(("Cached preview".to_owned(), palette::WARNING))
        }
        ThumbnailViewState::Loaded { stale: false, .. } => None,
        ThumbnailViewState::Loading => {
            Some(("Loading preview".to_owned(), palette::TEXT_SECONDARY))
        }
        ThumbnailViewState::Failed { message } => Some((
            format!("Preview unavailable: {message}"),
            palette::ERROR_TEXT,
        )),
    };
    let colors = palette_colors_from_hex(&wp.colors);
    let preview_visual: Element<'a, Message> = match state.thumb {
        ThumbnailViewState::Loaded { handle, .. } => iced_image(handle.clone())
            .width(Length::Fill)
            .height(Length::Fill)
            .content_fit(ContentFit::Cover)
            .border_radius(PREVIEW_RADIUS)
            .into(),
        _ => aurora_box(colors, PREVIEW_RADIUS, 0.9, 0.15, state.solid_fallback),
    };

    let (purity_text, purity_color) = purity_display(wp.purity);
    // Let the art own this surface; its identity and classification have a permanent caption
    // immediately below it instead of competing with content as overlaid badges.
    let preview_card = container(preview_visual)
        .width(Length::Fill)
        .height(Length::Fixed(164.0))
        .clip(true);
    let caption = row![
        text(format!("#{}", wp.id.as_str()))
            .font(FONT_SEMIBOLD)
            .size(18)
            .color(palette::TEXT_PRIMARY)
            .width(Length::Fill),
        text(purity_text)
            .font(FONT_SEMIBOLD)
            .size(12)
            .color(purity_color),
    ]
    .align_y(Alignment::Center)
    .spacing(8);
    let mut caption = column![caption].spacing(3);
    if let Some((note, ink)) = preview_note {
        caption = caption.push(
            text(note)
                .size(12)
                .font(FONT_SEMIBOLD)
                .color(ink)
                .wrapping(text::Wrapping::WordOrGlyph),
        );
    }
    let can_save = !wp.path.is_empty()
        && !matches!(
            state.download,
            DetailDownloadView::PickingLocation | DetailDownloadView::Downloading { .. }
        );
    let save_btn = focusable_button_with_radius(
        Id::new("inspector-save"),
        button(
            text(save_label(&state.download))
                .size(12)
                .font(FONT_SEMIBOLD),
        )
        .padding([7, 10])
        .width(Length::Fill)
        .style(primary_button_style()),
        can_save.then_some(Message::DetailDownloadOriginal),
        999.0,
    );

    // Long file paths remain readable without displacing keyboard actions on short windows.
    let feedback = save_feedback(&state.download).map(|(message, color)| {
        container(smooth(
            scrollable(
                text(message)
                    .size(12)
                    .font(FONT_SEMIBOLD)
                    .color(color)
                    .width(Length::Fill)
                    .wrapping(text::Wrapping::WordOrGlyph),
            )
            .id(Id::new("inspector-save-feedback-scroll"))
            .style(slim_scrollable_style())
            .height(Length::Shrink),
        ))
        .max_height(56.0)
        .width(Length::Fill)
    });

    let quick_look_btn = focusable_button_with_radius(
        Id::new("inspector-quick-look"),
        button(
            row![
                button_glyph(Icon::ActualSize, 13.0),
                text("Quick Look").size(12).font(FONT_SEMIBOLD),
                keycap_badge("Space"),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([6, 10])
        .width(Length::Fill)
        .style(secondary_button_style()),
        Some(Message::GalleryOpenQuickLook),
        999.0,
    );

    let secondary_actions = row![
        focusable_button_with_radius(
            Id::new("inspector-more-like"),
            button(text("More like this").size(12).font(FONT_SEMIBOLD))
                .padding([5, 10])
                .style(pill_button_style(false)),
            Some(Message::DetailMoreLikeThis(wp.id.clone())),
            999.0
        ),
        focusable_button_with_radius(
            Id::new("inspector-copy-page"),
            button(
                row![
                    button_glyph(Icon::Copy, 11.0),
                    text("Copy Link").size(12).font(FONT_SEMIBOLD),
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
            999.0
        ),
    ]
    .spacing(6)
    .wrap()
    .vertical_spacing(6);

    let mut content = column![
        preview_card,
        caption,
        wallpaper_facts(wp),
        secondary_actions,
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
                        text(hex.as_str()).size(12).font(FONT_SEMIBOLD),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                )
                .padding([5, 8])
                .style(pill_button_style(false)),
                Some(Message::DetailSearchColor(normalized)),
                999.0,
            );
            palette_row = palette_row.push(
                tooltip(
                    chip,
                    text("Filter gallery by this color")
                        .size(11)
                        .font(FONT_SEMIBOLD),
                    tooltip::Position::Top,
                )
                .style(tooltip_style()),
            );
        }

        content = content.push(
            container(
                column![
                    text("Palette")
                        .size(12)
                        .font(FONT_SEMIBOLD)
                        .color(palette::TEXT_PRIMARY),
                    palette_row.wrap().vertical_spacing(6),
                ]
                .spacing(8),
            )
            .padding([4, 0])
            .width(Length::Fill),
        );
    }

    let uploader_el: Element<'a, Message> = match &wp.uploader {
        Some(uploader) => focusable_button_with_radius(
            Id::new("inspector-uploader"),
            button(
                text(format!("@{}", uploader.username))
                    .size(12)
                    .font(FONT_SEMIBOLD),
            )
            .padding([5, 8])
            .style(pill_button_style(false)),
            Some(Message::DetailSelectUploader(uploader.username.clone())),
            999.0,
        ),
        None => text(if state.metadata_loading && !state.has_full_metadata {
            "Fetching uploader…"
        } else {
            "Unknown"
        })
        .size(12)
        .font(FONT_SEMIBOLD)
        .color(palette::TEXT_SECONDARY)
        .into(),
    };

    let info_card = container(
        column![
            row![
                text("Category")
                    .size(12)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_SECONDARY)
                    .width(Length::Fill),
                text(category_label(wp.category))
                    .size(12)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_PRIMARY),
            ]
            .align_y(Alignment::Center),
            row![
                text("Uploader")
                    .size(12)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_SECONDARY)
                    .width(Length::Fill),
                uploader_el,
            ]
            .align_y(Alignment::Center),
            row![
                text("Created")
                    .size(12)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_SECONDARY)
                    .width(Length::Fill),
                text(wp.created_at.as_str())
                    .size(11)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_SECONDARY),
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(7),
    )
    .padding([4, 0])
    .width(Length::Fill);
    content = content
        .push(rule::horizontal(1).style(subtle_rule_style()))
        .push(info_card);
    if !wp.source.trim().is_empty() {
        content = content.push(
            text(format!("Source: {}", wp.source))
                .size(12)
                .font(FONT_SEMIBOLD)
                .color(palette::TEXT_SECONDARY)
                .wrapping(text::Wrapping::WordOrGlyph),
        );
    }

    let tags_body: Element<'a, Message> = if !wp.tags.is_empty() {
        wp.tags
            .iter()
            .fold(row![].spacing(5), |r, tag| {
                r.push(focusable_button_with_radius(
                    Id::from(format!("inspector-tag-{}", tag.id)),
                    button(text(format!("#{}", tag.name)).size(12).font(FONT_SEMIBOLD))
                        .padding([5, 8])
                        .style(pill_button_style(false)),
                    Some(Message::DetailSelectTag {
                        id: tag.id,
                        name: tag.name.clone(),
                    }),
                    999.0,
                ))
            })
            .wrap()
            .vertical_spacing(5)
            .into()
    } else if state.metadata_error.is_some() {
        text("Tags unavailable.")
            .size(12)
            .font(FONT_SEMIBOLD)
            .color(palette::TEXT_SECONDARY)
            .into()
    } else if state.metadata_loading && !state.has_full_metadata {
        text("Fetching tags…")
            .size(12)
            .font(FONT_SEMIBOLD)
            .color(palette::TEXT_SECONDARY)
            .into()
    } else if state.has_full_metadata {
        text("No tags attached.")
            .size(12)
            .font(FONT_SEMIBOLD)
            .color(palette::TEXT_SECONDARY)
            .into()
    } else {
        text("Tags appear once details load.")
            .size(12)
            .font(FONT_SEMIBOLD)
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
        .padding([4, 0])
        .width(Length::Fill),
    );

    if let Some(error) = state.metadata_error {
        content = content.push(
            column![
                text("Couldn't load full details.")
                    .size(12)
                    .font(FONT_SEMIBOLD)
                    .color(palette::ERROR_TEXT),
                text(error)
                    .size(11)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_SECONDARY),
                focusable_button_with_radius(
                    Id::new("inspector-retry-metadata"),
                    button(text("Retry").size(12).font(FONT_SEMIBOLD))
                        .padding([5, 12])
                        .style(secondary_button_style()),
                    Some(Message::InspectorRetryMetadata),
                    999.0
                ),
            ]
            .spacing(6),
        );
    }
    // Keep the button row at a stable tree index when a result appears:
    // an in-flight Save can regain keyboard focus without jumping to the metadata.
    let mut footer_status = column![rule::horizontal(1).style(subtle_rule_style())].spacing(5);
    if let Some(feedback) = feedback {
        footer_status = footer_status.push(feedback);
    }
    let mut footer = column![footer_status].spacing(7);
    // The detail viewport scrolls independently; Quick Look and Save stay available below it.
    footer = footer.push(
        row![
            container(quick_look_btn).width(Length::FillPortion(1)),
            container(save_btn).width(Length::FillPortion(1)),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    );

    dock(inspector_panel(
        column![
            header,
            rule::horizontal(1).style(subtle_rule_style()),
            smooth(
                scrollable(content)
                    .id(Id::new("inspector-scroll"))
                    // Reserve a gutter so the scrollbar never paints over full-width buttons,
                    // fact rows or end-aligned values.
                    .direction(scrollable::Direction::Vertical(
                        scrollable::Scrollbar::new()
                            .width(INSPECTOR_SCROLLBAR_WIDTH)
                            .scroller_width(INSPECTOR_SCROLLBAR_WIDTH)
                            .spacing(INSPECTOR_SCROLLBAR_GAP),
                    ))
                    .style(slim_scrollable_style())
                    .height(Length::Fill)
            ),
            footer,
        ]
        .spacing(10),
        state.glass,
    ))
}

fn save_label(download: &DetailDownloadView<'_>) -> String {
    match download {
        DetailDownloadView::PickingLocation => "Choosing location…".into(),
        DetailDownloadView::Downloading {
            bytes_written: 0, ..
        } => "Saving…".into(),
        DetailDownloadView::Downloading {
            bytes_written,
            total_bytes,
            ..
        } => {
            let written = format_file_size(*bytes_written);
            match total_bytes {
                Some(total) if *total > 0 => {
                    format!("Saving {written} / {}", format_file_size(*total))
                }
                _ => format!("Saving {written}"),
            }
        }
        DetailDownloadView::Failed { .. } => "Try again".into(),
        DetailDownloadView::Idle | DetailDownloadView::Saved { .. } => "Save original".into(),
    }
}

fn save_feedback(download: &DetailDownloadView<'_>) -> Option<(String, Color)> {
    match download {
        DetailDownloadView::Saved {
            path,
            collision_renamed,
            ..
        } => {
            let label = if *collision_renamed {
                "Saved with a new name"
            } else {
                "Saved"
            };
            Some((format!("{label}: {}", path.display()), palette::SUCCESS))
        }
        DetailDownloadView::Failed { message, part_path } => {
            let mut error = format!("Couldn't save. {message}");
            if let Some(part) = part_path {
                error.push_str(&format!("\nPartial file kept at {}", part.display()));
            }
            Some((error, palette::ERROR_TEXT))
        }
        _ => None,
    }
}

/// The inspector floats as one glass panel; its content keeps the old padding and width.
fn inspector_panel<'a>(
    body: impl Into<Element<'a, Message>>,
    ctx: GlassCtx,
) -> Element<'a, Message> {
    glass_panel(
        container(body)
            .padding([12, 14])
            .width(Length::Fixed(INSPECTOR_PANEL_WIDTH))
            .height(Length::Fill),
        ctx,
    )
    .radius(glass::RADIUS_PANEL)
    .large(true)
    .shadows(glass::SHADOW_PANEL)
    .into()
}

/// Preview card radius, concentric with the panel it sits in (`RADIUS_PANEL` minus its padding).
const PREVIEW_RADIUS: f32 = glass::concentric_radius(glass::RADIUS_PANEL, 14.0);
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn inspector_feedback_distinguishes_failure_from_completion() {
        let target = Path::new("wall (1).jpg");
        let saving = DetailDownloadView::Downloading {
            target,
            bytes_written: 512,
            total_bytes: None,
        };
        assert_eq!(save_label(&saving), "Saving 512 B");
        assert!(save_feedback(&saving).is_none());
        let failed = DetailDownloadView::Failed {
            message: "Disk full.",
            part_path: Some(Path::new("wall.part")),
        };
        assert_eq!(save_label(&failed), "Try again");
        let error = save_feedback(&failed).unwrap().0;
        assert!(error.contains("Disk full.") && error.contains("wall.part"));
        let saved = DetailDownloadView::Saved {
            path: target,
            bytes_written: 512,
            collision_renamed: true,
        };
        assert_eq!(save_label(&saved), "Save original");
        let status = save_feedback(&saved).unwrap().0;
        assert!(status.contains("new name") && status.contains("wall (1).jpg"));
        assert!(save_feedback(&DetailDownloadView::Idle).is_none());
    }
}
