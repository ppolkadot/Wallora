use std::fmt;

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::widget::{Tree, Widget};
use iced::mouse;
use iced::widget::{
    Space, button, column, container, image as iced_image, mouse_area, row, stack, text,
};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length};
use wallora_core::domain::{Category, Purity, Thumbs, Wallpaper};
use wallora_core::services::ImageSource;

use crate::icons::{Icon, icon};
use crate::message::{GalleryKind, Message};
use crate::theme::{
    FONT_SEMIBOLD, badge_chip_style, ghost_icon_button_style, hc, is_high_contrast, palette,
    secondary_button_style,
};
use crate::widgets::aurora_shader::{aurora_box, palette_colors_from_hex};

/// A renderer layer clips Cover artwork even on the software fallback, which does
/// not apply Iced Image’s individual crop rectangle to the raster mask.
struct ClippedArtwork<'a>(Element<'a, Message>);

impl Widget<Message, iced::Theme, iced::Renderer> for ClippedArtwork<'_> {
    fn size(&self) -> iced::Size<Length> {
        self.0.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.0.as_widget_mut().layout(tree, renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &iced::Rectangle,
    ) {
        if let Some(bounds) = layout.bounds().intersection(viewport) {
            renderer.with_layer(bounds, |renderer| {
                self.0
                    .as_widget()
                    .draw(tree, renderer, theme, style, layout, cursor, &bounds);
            });
        }
    }
}

pub const TILE_CARD_H: f32 = 168.0;
// Cover is rectangle-clipped by the tiny-skia fallback. Use the same geometry on GPU, edges and
// both selection bands so no source pixels can protrude from a pretend rounded mask.
pub const TILE_RADIUS: f32 = 0.0;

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

/// Width of each of the two selection rings (light outer, dark inner) in logical px.
pub const SELECTION_RING_WIDTH: f32 = 2.0;

/// The rating is always spelled out; neither background imagery nor its colour carries the meaning.
fn purity_badge(purity: Purity) -> (&'static str, Color) {
    match purity {
        Purity::Sfw => ("SFW", palette::TEXT_SECONDARY),
        Purity::Sketchy => ("Sketchy", palette::WARNING),
        Purity::Nsfw => ("NSFW", palette::ERROR_TEXT),
    }
}

fn resolution_label(value: &str, x: u32, y: u32) -> String {
    if !value.trim().is_empty() {
        value.trim().replace('x', "\u{00d7}")
    } else if x > 0 && y > 0 {
        format!("{x}\u{00d7}{y}")
    } else {
        "Size unknown".into()
    }
}

// The source often has no title. Use its real ID, not an invented image description.
fn file_note(mime: &str, bytes: u64) -> Option<String> {
    let kind = match mime.to_ascii_lowercase().as_str() {
        "image/jpeg" => "JPEG",
        "image/png" => "PNG",
        "image/webp" => "WebP",
        "image/gif" => "GIF",
        "image/avif" => "AVIF",
        _ => "",
    };
    let size = match bytes {
        0 => String::new(),
        1..=1023 => format!("{bytes} B"),
        1024..=1_048_575 => format!("{:.0} KiB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MiB", bytes as f64 / 1_048_576.0),
    };
    match (kind.is_empty(), size.is_empty()) {
        (true, true) => None,
        (false, true) => Some(kind.into()),
        (true, false) => Some(size),
        (false, false) => Some(format!("{kind}  /  {size}")),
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
            let img = Element::new(ClippedArtwork(img.into()));
            if stale {
                let badge = container(
                    container(
                        row![
                            icon(Icon::WifiOff, 11.0, palette::WARNING),
                            text("Cached")
                                .size(11)
                                .font(FONT_SEMIBOLD)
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
                img
            }
        }
        ThumbnailViewState::Loading => {
            let colors = palette_colors_from_hex(&props.wallpaper.colors);
            aurora_box(colors, TILE_RADIUS, 0.92, 0.0, props.solid_fallback)
        }
        ThumbnailViewState::Failed { message } => container(
            column![
                row![
                    icon(Icon::WifiOff, 14.0, palette::ERROR_TEXT),
                    text("Preview unavailable")
                        .size(12)
                        .font(FONT_SEMIBOLD)
                        .color(palette::TEXT_PRIMARY),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
                // Keep retry before potentially long error details so it fits a short card.
                button(text("Retry (R)").size(11).font(FONT_SEMIBOLD))
                    .padding([3, 10])
                    .style(secondary_button_style())
                    .on_press(Message::RetryThumbnail {
                        kind: props.kind,
                        id: props.wallpaper.id.clone(),
                    }),
                text(message)
                    .size(11)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_SECONDARY),
            ]
            .spacing(3)
            .align_x(Alignment::Center),
        )
        .padding([4, 7])
        .clip(true)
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

    // Photos-style captions sit on the canvas with a local tint over native glass. A filename
    // is the quick-open action. Selecting the photo still selects the item for the inspector.
    let compact_line = h < 180.0 && w >= 275.0;
    let caption_height = if compact_line { 30.0 } else { 44.0 };
    let (purity, tint) = purity_badge(props.wallpaper.purity);
    let category = match props.wallpaper.category {
        Category::General => "General",
        Category::Anime => "Anime",
        Category::People => "People",
    };
    let resolution = resolution_label(
        &props.wallpaper.resolution,
        props.wallpaper.dimension_x,
        props.wallpaper.dimension_y,
    );
    let identity = button(
        row![
            text(format!("#{}", props.wallpaper.id))
                .size(13)
                .font(FONT_SEMIBOLD),
            icon(Icon::ChevronRight, 10.0, palette::TEXT_SECONDARY),
        ]
        .spacing(3)
        .align_y(Alignment::Center),
    )
    .padding([0, 0])
    .style(ghost_icon_button_style(false))
    .on_press(Message::GalleryOpenTile {
        kind: props.kind,
        index: props.index,
    });
    let dimensions = text(resolution)
        .size(11)
        .font(FONT_SEMIBOLD)
        .color(palette::TEXT_SECONDARY);
    let rating = text(purity).size(11).font(FONT_SEMIBOLD).color(tint);
    let caption: Element<'a, Message> = if compact_line {
        row![
            identity,
            Space::new().width(Length::Fill),
            dimensions,
            rating
        ]
        .spacing(7)
        .align_y(Alignment::Center)
        .into()
    } else {
        let mut title = row![identity].spacing(7).align_y(Alignment::Center);
        if w >= 245.0 {
            // An uploader is not necessarily the artist. Never synthesize a title or attribution.
            let uploader = props
                .wallpaper
                .uploader
                .as_ref()
                .map(|u| u.username.trim())
                .filter(|name| !name.is_empty());
            let provenance = match uploader {
                Some(name) => {
                    let mut value: String = name.chars().take(18).collect();
                    if name.chars().count() > 18 {
                        value.push('\u{2026}');
                    }
                    format!("Uploaded by @{value}")
                }
                None => category.to_owned(),
            };
            title = title.push(
                text(provenance)
                    .size(11)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_SECONDARY),
            );
        }
        column![
            title,
            row![dimensions, rating]
                .spacing(9)
                .align_y(Alignment::Center)
        ]
        .spacing(1)
        .align_x(Alignment::Start)
        .into()
    };
    let caption = container(caption)
        .width(Length::Fill)
        .height(caption_height)
        .padding([0.0, crate::theme::glass::PANE_INSET])
        .align_left(Length::Fill)
        .center_y(caption_height)
        .style(move |theme| {
            let mut style = crate::theme::reading_tint_style(!props.solid_fallback)(theme);
            style.border.radius = iced::border::bottom(8.0);
            style
        });
    let mut preview = stack![artwork].width(Length::Fill).height(Length::Fill);
    if (props.always_show_meta || props.selected || props.hovered)
        && !matches!(props.state, ThumbnailViewState::Failed { .. })
        && let Some(note) = file_note(&props.wallpaper.file_type, props.wallpaper.file_size)
    {
        let facts = container(text(note).size(11).font(FONT_SEMIBOLD).color(Color::WHITE))
            .padding([3, 7])
            .style(|_| container::Style {
                background: Some(Background::Color(Color::from_rgba8(12, 13, 16, 0.94))),
                border: Border {
                    radius: 4.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            });
        preview = preview.push(
            container(facts)
                .padding(7)
                .align_bottom(Length::Fill)
                .align_left(Length::Fill),
        );
    }
    let mut layers = preview;
    let selected = props.selected;
    // Hover adds a light edge only to the picture. No out-of-flow shadow or float can cover
    // neighbours, swallow wheel input, or make a wall of boxed cards.
    let lift = ((props.hover_scale.clamp(1.0, 1.06) - 1.0) / 0.035).clamp(0.0, 1.0);
    if selected {
        // The outside band borders the canvas; the inside band borders the photo. The
        // bright outside edge stays distinct on the workspace and the dark inner edge
        // stays visible even when the source pixels are near-white.
        layers = layers.push(
            container(Space::new().width(Length::Fill).height(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill)
                .style(|theme| container::Style {
                    border: Border {
                        radius: TILE_RADIUS.into(),
                        width: SELECTION_RING_WIDTH,
                        color: if is_high_contrast(theme) {
                            hc::HIGHLIGHT
                        } else {
                            palette::TEXT_PRIMARY
                        },
                    },
                    ..Default::default()
                }),
        );
        layers = layers.push(
            container(
                container(Space::new().width(Length::Fill).height(Length::Fill))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(|theme| container::Style {
                        border: Border {
                            radius: TILE_RADIUS.into(),
                            width: SELECTION_RING_WIDTH,
                            color: if is_high_contrast(theme) {
                                hc::FACE
                            } else {
                                palette::CANVAS
                            },
                        },
                        ..Default::default()
                    }),
            )
            .padding(SELECTION_RING_WIDTH)
            .width(Length::Fill)
            .height(Length::Fill),
        );
    } else {
        let hovered = props.hovered;
        layers = layers.push(
            container(Space::new().width(Length::Fill).height(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |theme| container::Style {
                    border: Border {
                        radius: TILE_RADIUS.into(),
                        width: if hovered { 1.0 + lift } else { 1.0 },
                        color: if is_high_contrast(theme) {
                            hc::TEXT
                        } else if hovered {
                            palette::BORDER_ESSENTIAL
                        } else {
                            palette::BORDER_SUBTLE
                        },
                    },
                    ..Default::default()
                }),
        );
    }
    let picture = container(layers)
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(|_| container::Style {
            background: Some(palette::SURFACE.into()),
            border: Border {
                radius: TILE_RADIUS.into(),
                ..Default::default()
            },
            ..Default::default()
        });
    let card_shell = container(column![picture, caption]).width(w).height(h);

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_caption_keeps_reported_dimensions_and_does_not_invent_missing_facts() {
        assert_eq!(resolution_label("1920x1080", 0, 0), "1920\u{00d7}1080");
        assert_eq!(resolution_label("", 512, 768), "512\u{00d7}768");
        assert_eq!(resolution_label("", 512, 0), "Size unknown");
        assert_eq!(file_note("application/octet-stream", 0), None);
        assert_eq!(file_note("IMAGE/PNG", 0).as_deref(), Some("PNG"));
        assert_eq!(
            file_note("image/jpeg", 1_572_864).as_deref(),
            Some("JPEG  /  1.5 MiB")
        );
        assert_eq!(purity_badge(Purity::Nsfw).0, "NSFW");
        assert_eq!(purity_badge(Purity::Sfw).1, palette::TEXT_SECONDARY);
    }

    fn synthetic_wallpaper() -> Wallpaper {
        Wallpaper {
            id: "abc123".into(),
            url: String::new(),
            short_url: None,
            uploader: Some(wallora_core::domain::Uploader {
                username: "sample-uploader".into(),
                group: String::new(),
                avatar: None,
            }),
            views: 0,
            favorites: 0,
            source: String::new(),
            purity: Purity::Sketchy,
            category: Category::Anime,
            dimension_x: 1920,
            dimension_y: 1080,
            resolution: String::new(),
            ratio: String::new(),
            file_size: 0,
            file_type: "image/png".into(),
            created_at: String::new(),
            colors: Vec::new(),
            path: String::new(),
            tags: Vec::new(),
            thumbs: Thumbs {
                large: String::new(),
                small: String::new(),
                original: String::new(),
            },
        }
    }

    #[test]
    fn selected_tile_raster_separates_canvas_and_art_even_at_square_corners() {
        use iced::advanced::{
            layout::{Layout, Limits},
            renderer::Headless,
            widget::Tree,
        };
        use iced::{Font, Pixels, Rectangle, Size};
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut renderer = runtime
            .block_on(<iced::Renderer as Headless>::new(
                Font::default(),
                Pixels(16.0),
                Some("tiny-skia"),
            ))
            .unwrap();
        let sample = synthetic_wallpaper();
        let bounds = Rectangle::with_size(Size::new(200.0, 150.0));
        for (theme, canvas) in [
            (crate::theme::wallora_theme(), palette::CANVAS),
            (crate::theme::wallora_high_contrast_theme(), Color::BLACK),
        ] {
            for rgb in [[240, 240, 236, 255], [11, 11, 13, 255]] {
                let handle = iced_image::Handle::from_rgba(24, 24, rgb.repeat(24 * 24));
                let mut card = view(ThumbnailCardProps {
                    kind: GalleryKind::Home,
                    index: 0,
                    wallpaper: &sample,
                    state: ThumbnailViewState::Loaded {
                        handle: &handle,
                        stale: false,
                    },
                    selected: true,
                    hovered: false,
                    width: 200.0,
                    height: 150.0,
                    hover_scale: 1.0,
                    tile_fit_cover: true,
                    always_show_meta: false,
                    solid_fallback: true,
                });
                let mut tree = Tree::new(&card);
                let node = card.as_widget_mut().layout(
                    &mut tree,
                    &renderer,
                    &Limits::new(Size::ZERO, bounds.size()),
                );
                iced::advanced::Renderer::reset(&mut renderer, bounds);
                card.as_widget().draw(
                    &tree,
                    &mut renderer,
                    &theme,
                    &renderer::Style {
                        text_color: theme.palette().text,
                    },
                    Layout::new(&node),
                    mouse::Cursor::Unavailable,
                    &bounds,
                );
                let bytes = renderer.screenshot(Size::new(200, 150), 1.0, canvas);
                let pixel = |x: usize, y: usize| {
                    let o = (y * 200 + x) * 4;
                    Color::from_rgb8(bytes[o], bytes[o + 1], bytes[o + 2])
                };
                assert!(
                    contrast(pixel(0, 50), canvas) > 7.0,
                    "outside edge must stand off the workspace"
                );
                assert!(
                    contrast(pixel(0, 0), canvas) > 7.0,
                    "square photo corner must be covered by its ring"
                );
                assert!(
                    contrast(pixel(0, 50), pixel(3, 50)) > 7.0,
                    "both bands are visible"
                );
                if rgb[0] > 200 {
                    assert!(
                        contrast(pixel(3, 50), pixel(8, 50)) > 10.0,
                        "inside edge separates bright art"
                    );
                } else {
                    assert!(
                        contrast(pixel(0, 50), pixel(8, 50)) > 7.0,
                        "outer rim separates dark art"
                    );
                }
            }
        }
    }

    #[test]
    fn library_captions_remain_legible_inside_real_tiny_skia_card_bounds_without_hover() {
        use iced::advanced::{
            layout::{Layout, Limits},
            renderer::Headless,
            widget::{Id, Tree, operation::Operation},
        };
        use iced::{Font, Pixels, Rectangle, Size};

        #[derive(Default)]
        struct Labels(Vec<(String, Rectangle)>);
        impl Operation for Labels {
            fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
                visit(self);
            }
            fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, value: &str) {
                self.0.push((value.into(), bounds));
            }
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut renderer = runtime
            .block_on(<iced::Renderer as Headless>::new(
                Font::default(),
                Pixels(16.0),
                Some("tiny-skia"),
            ))
            .expect("local CPU renderer");
        let sample = synthetic_wallpaper();
        let pink = [226, 12, 198, 255].repeat(20 * 30);
        let handle = iced_image::Handle::from_rgba(20, 30, pink);
        for (w, h, pin) in [
            (160.0, 132.0, false),
            (285.0, 151.0, false),
            (340.0, 218.0, true),
        ] {
            let mut card = view(ThumbnailCardProps {
                kind: GalleryKind::Home,
                index: 0,
                wallpaper: &sample,
                state: ThumbnailViewState::Loaded {
                    handle: &handle,
                    stale: false,
                },
                selected: false,
                hovered: false,
                width: w,
                height: h,
                hover_scale: 1.0,
                tile_fit_cover: true,
                always_show_meta: pin,
                solid_fallback: false,
            });
            let mut tree = Tree::new(&card);
            let node = card.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &Limits::new(Size::ZERO, Size::new(w, h)),
            );
            let mut labels = Labels::default();
            card.as_widget_mut()
                .operate(&mut tree, Layout::new(&node), &renderer, &mut labels);
            for wanted in ["#abc123", "1920\u{00d7}1080", "Sketchy"] {
                let (_, r) = labels
                    .0
                    .iter()
                    .find(|(s, _)| s == wanted)
                    .expect("permanent fact");
                if wanted.starts_with('#') || (h >= 180.0 && wanted.starts_with("1920")) {
                    assert!(
                        (r.x - crate::theme::glass::PANE_INSET).abs() <= 1.0,
                        "filename and resolution follow the caption inset: {r:?}"
                    );
                }
                assert!(
                    r.width > 0.0 && r.height > 0.0,
                    "{wanted} has no usable bounds"
                );
                assert!(
                    r.x >= 0.0 && r.x + r.width <= w + 1.0,
                    "{wanted}: {r:?}, card width {w}"
                );
                assert!(
                    r.y >= h - 47.0 && r.y + r.height <= h + 1.0,
                    "{wanted}: {r:?}, card height {h}; it belongs below the art"
                );
            }
            assert_eq!(labels.0.iter().any(|(s, _)| s == "PNG"), pin);
            assert_eq!(
                labels
                    .0
                    .iter()
                    .any(|(s, _)| s == "Uploaded by @sample-uploader"),
                w >= 245.0 && h >= 180.0,
                "only a roomy caption should label the verified uploader"
            );
            let bounds = Rectangle::with_size(Size::new(w, h));
            iced::advanced::Renderer::reset(&mut renderer, bounds);
            card.as_widget().draw(
                &tree,
                &mut renderer,
                &crate::theme::wallora_theme(),
                &renderer::Style {
                    text_color: palette::TEXT_PRIMARY,
                },
                Layout::new(&node),
                mouse::Cursor::Unavailable,
                &bounds,
            );
            let pixels = renderer.screenshot(Size::new(w as u32, h as u32), 1.0, Color::WHITE);
            let sample = ((h as usize - 2) * w as usize + w as usize / 2) * 4;
            let backdrop = Color::from_rgb8(pixels[sample], pixels[sample + 1], pixels[sample + 2]);
            for ink in [palette::TEXT_PRIMARY, palette::TEXT_SECONDARY] {
                assert!(
                    crate::theme::tests::relative_luminance(backdrop)
                        < crate::theme::tests::relative_luminance(ink)
                        && crate::theme::tests::contrast_ratio(ink, backdrop) >= 4.5,
                    "caption ink {ink:?} must remain light and legible over {backdrop:?}"
                );
            }
            let is_art = |p: &[u8; 4]| p[0] > 200 && p[1] < 28 && p[2] > 170;
            assert!(
                pixels.as_chunks::<4>().0.iter().any(is_art),
                "synthetic artwork is visible"
            );
            let caption = (h as usize - 22) * w as usize * 4;
            assert!(
                !pixels[caption..].as_chunks::<4>().0.iter().any(is_art),
                "Cover must not paint into the caption at {w}x{h}"
            );
        }
    }

    fn luminance(color: Color) -> f32 {
        fn linear(channel: f32) -> f32 {
            if channel <= 0.03928 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }

    fn contrast(a: Color, b: Color) -> f32 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    /// The selected tile paints a light outer ring and a dark inner ring, so at least one of them
    /// reaches the 3:1 non-text contrast floor against a tile edge of any lightness. A single
    /// light ring (the previous design) is 1.09:1 against a white wallpaper.
    #[test]
    fn selection_rings_keep_three_to_one_on_white_black_and_amber_tiles() {
        let amber = Color::from_rgb8(224, 144, 32);
        for edge in [Color::WHITE, Color::BLACK, amber, palette::SURFACE] {
            let best = contrast(palette::CANVAS, edge).max(contrast(palette::TEXT_PRIMARY, edge));
            assert!(best >= 3.0, "selection ring vs {edge:?}: {best}");
        }
        assert!(
            contrast(palette::TEXT_PRIMARY, Color::WHITE) < 1.2,
            "documents why a single light ring is not enough"
        );
        assert!(contrast(palette::CANVAS, palette::TEXT_PRIMARY) >= 3.0);
    }
}
