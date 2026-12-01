use std::fmt;

use iced::mouse;
use iced::widget::{
    Space, button, column, container, image as iced_image, mouse_area, row, stack, text,
};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length, Shadow, Vector};
use wallora_core::domain::{Purity, Thumbs, Wallpaper};
use wallora_core::services::ImageSource;

use crate::icons::{Icon, icon};
use crate::message::{GalleryKind, Message};
use crate::theme::{FONT_MEDIUM, FONT_MONO, FONT_SEMIBOLD, badge_chip_style, palette};
use crate::widgets::aurora_shader::{aurora_box, palette_colors_from_hex};

pub const TILE_CARD_H: f32 = 168.0;
pub const TILE_RADIUS: f32 = 12.0;

#[derive(Clone)]
pub struct LoadedThumbnail {
    pub handle: iced_image::Handle,
    pub stale: bool,
    pub source: ImageSource,
}

impl fmt::Debug for LoadedThumbnail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoadedThumbnail")
            .field("stale", &self.stale)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy)]
pub enum ThumbnailViewState<'a> {
    Loading,
    Loaded {
        handle: &'a iced_image::Handle,
        stale: bool,
    },
    Failed {
        message: &'a str,
    },
}

pub struct ThumbnailCardProps<'a> {
    pub kind: GalleryKind,
    pub index: usize,
    pub wallpaper: &'a Wallpaper,
    pub state: ThumbnailViewState<'a>,
    pub selected: bool,
    pub hovered: bool,
    pub width: f32,
    pub height: f32,
    pub hover_scale: f32,
    pub tile_fit_cover: bool,
    pub always_show_meta: bool,
    pub solid_fallback: bool,
}

/// Chooses the API-supplied thumbnail URL matching upstream `thumb_size` preferences without ever
/// constructing thumbnail URLs locally.
pub fn select_thumbnail_url<'a>(thumbs: &'a Thumbs, preferred: &str) -> &'a str {
    let candidate = match preferred.trim().to_ascii_lowercase().as_str() {
        "small" => thumbs.small.as_str(),
        "orig" | "original" => thumbs.original.as_str(),
        _ => thumbs.large.as_str(),
    };
    if !candidate.is_empty() {
        return candidate;
    }
    [
        thumbs.large.as_str(),
        thumbs.original.as_str(),
        thumbs.small.as_str(),
    ]
    .into_iter()
    .find(|url| !url.is_empty())
    .unwrap_or("")
}

/// Non-color-only purity indicator (`shape + label + semantic tint`) for high accessibility.
fn purity_badge(purity: Purity) -> (&'static str, Color) {
    match purity {
        Purity::Sfw => ("● SFW", palette::SUCCESS),
        Purity::Sketchy => ("▲ Sketchy", palette::WARNING),
        Purity::Nsfw => ("■ NSFW", palette::ERROR_TEXT),
    }
}

pub fn view<'a>(props: ThumbnailCardProps<'a>) -> Element<'a, Message> {
    let w = props.width.max(160.0);
    let h = props.height.max(110.0);
    let fit = if props.tile_fit_cover {
        ContentFit::Cover
    } else {
        ContentFit::Contain
    };

    let artwork: Element<'a, Message> = match props.state {
        ThumbnailViewState::Loaded { handle, stale } => {
            let img = iced_image(handle.clone())
                .width(Length::Fill)
                .height(Length::Fill)
                .border_radius(TILE_RADIUS)
                .content_fit(fit);
            if stale {
                let badge = container(
                    container(
                        row![
                            icon(Icon::WifiOff, 11.0, palette::WARNING),
                            text("Cached")
                                .size(11)
                                .font(FONT_MEDIUM)
                                .color(palette::WARNING),
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                    )
                    .padding([3, 8])
                    .style(badge_chip_style(palette::WARNING)),
                )
                .padding(8);
                stack![img, badge]
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
            } else {
                img.into()
            }
        }
        ThumbnailViewState::Loading => {
            let colors = palette_colors_from_hex(&props.wallpaper.colors);
            aurora_box(colors, TILE_RADIUS, 0.92, 0.0, props.solid_fallback)
        }
        ThumbnailViewState::Failed { message } => container(
            column![
                icon(Icon::WifiOff, 18.0, palette::ERROR_TEXT),
                text("Thumbnail unavailable")
                    .size(12)
                    .font(FONT_SEMIBOLD)
                    .color(palette::ERROR_TEXT),
                text(message).size(11).color(palette::TEXT_SECONDARY),
                // Keyboard users select the tile and press R (see GridKey::RetryThumbnail).
                button(text("Retry (R)").size(12).font(FONT_MEDIUM))
                    .padding([6, 12])
                    .on_press(Message::RetryThumbnail {
                        kind: props.kind,
                        id: props.wallpaper.id.clone(),
                    }),
            ]
            .spacing(6)
            .align_x(Alignment::Center),
        )
        .padding(10)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(palette::SURFACE)),
            border: Border {
                radius: TILE_RADIUS.into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into(),
    };

    let show_meta = props.hovered || props.selected || props.always_show_meta;
    let mut layers = stack![artwork].width(Length::Fill).height(Length::Fill);

    if show_meta {
        let resolution_label = if props.wallpaper.resolution.is_empty() {
            format!(
                "{}×{}",
                props.wallpaper.dimension_x, props.wallpaper.dimension_y
            )
        } else {
            props.wallpaper.resolution.replace('x', "×")
        };
        let (purity_label, purity_color) = purity_badge(props.wallpaper.purity);

        let mut left_meta = row![
            text(resolution_label)
                .size(11)
                .font(FONT_MONO)
                .color(palette::TEXT_PRIMARY),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        if props.wallpaper.file_type.eq_ignore_ascii_case("image/png") {
            left_meta = left_meta.push(
                container(
                    text("PNG")
                        .size(10)
                        .font(FONT_SEMIBOLD)
                        .color(palette::TEXT_PRIMARY),
                )
                .padding([1, 5])
                .style(|_| container::Style {
                    background: Some(Background::Color(Color {
                        a: 0.16,
                        ..Color::WHITE
                    })),
                    border: Border {
                        radius: 4.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
            );
        }

        let mut hud_row = row![
            container(left_meta).width(Length::Fill),
            text(purity_label)
                .size(11)
                .font(FONT_MEDIUM)
                .color(purity_color),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        if props.hovered {
            hud_row = hud_row.push(
                button(icon(Icon::ActualSize, 12.0, palette::TEXT_PRIMARY))
                    .padding(6)
                    .style(|_, _| button::Style {
                        background: Some(Background::Color(Color {
                            a: 0.14,
                            ..Color::WHITE
                        })),
                        border: Border {
                            radius: 6.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    })
                    .on_press(Message::GalleryOpenTile {
                        kind: props.kind,
                        index: props.index,
                    }),
            );
        }

        let hud_pill = container(hud_row)
            .padding([5, 9])
            .width(Length::Fill)
            .style(|_| container::Style {
                background: Some(Background::Color(palette::SCRIM_HUD)),
                border: Border {
                    radius: 8.0.into(),
                    width: 1.0,
                    color: palette::BORDER_SPECULAR,
                },
                ..Default::default()
            });

        let hud_overlay =
            container(column![Space::new().height(Length::Fill), hud_pill].height(Length::Fill))
                .padding(7)
                .width(Length::Fill)
                .height(Length::Fill);

        layers = layers.push(hud_overlay);
    }

    let selected = props.selected;
    let hovered = props.hovered;
    // Hover feedback stays inside the tile's own bounds. Lifting the tile into an Iced `Float`
    // overlay made the base gallery lose the cursor, which swallowed wheel scrolling and let the
    // enlarged card cover its neighbours. The animated hover progress now drives shadow depth.
    let lift = ((props.hover_scale.clamp(1.0, 1.06) - 1.0) / 0.035).clamp(0.0, 1.0);
    let border_frame = container(Space::new().width(Length::Fill).height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: None,
            border: Border {
                radius: TILE_RADIUS.into(),
                width: if selected {
                    2.0
                } else if hovered {
                    1.5
                } else {
                    1.0
                },
                color: if selected {
                    palette::TEXT_PRIMARY
                } else if hovered {
                    palette::BORDER_SPECULAR
                } else {
                    palette::BORDER_SUBTLE
                },
            },
            ..Default::default()
        });
    layers = layers.push(border_frame);

    let card_shell = container(layers)
        .width(w)
        .height(h)
        .style(move |_| container::Style {
            background: Some(Background::Color(palette::SURFACE)),
            border: Border {
                radius: TILE_RADIUS.into(),
                ..Default::default()
            },
            shadow: if selected {
                Shadow {
                    color: Color {
                        a: 0.48,
                        ..Color::BLACK
                    },
                    offset: Vector::new(0.0, 8.0),
                    blur_radius: 20.0,
                }
            } else {
                Shadow {
                    color: Color {
                        a: 0.22 + 0.26 * lift,
                        ..Color::BLACK
                    },
                    offset: Vector::new(0.0, 4.0 + 4.0 * lift),
                    blur_radius: 10.0 + 10.0 * lift,
                }
            },
            ..Default::default()
        });

    mouse_area(card_shell)
        .interaction(mouse::Interaction::Pointer)
        .on_enter(Message::GalleryHoverEnter {
            kind: props.kind,
            index: props.index,
        })
        .on_exit(Message::GalleryHoverExit {
            kind: props.kind,
            index: props.index,
        })
        .on_press(Message::GallerySelectTile {
            kind: props.kind,
            index: props.index,
        })
        .on_double_click(Message::GalleryOpenTile {
            kind: props.kind,
            index: props.index,
        })
        .into()
}
