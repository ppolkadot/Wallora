use iced::animation::Easing;
use iced::mouse;
use iced::widget::{
    Id, Space, button, column, container, mouse_area, row, rule, slider, text, tooltip,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Shadow, Vector, window};
use wallora_core::domain::{MAX_TILE_TARGET_WIDTH_PX, MIN_TILE_TARGET_WIDTH_PX};

use crate::icons::{Icon, icon};
use crate::theme::{
    FONT_MEDIUM, FONT_MONO, FONT_REGULAR, FONT_SEMIBOLD, apple_slider_style, bento_card_style,
    ghost_icon_button_style, hud_pill_style, palette, pill_button_style, segmented_item_style,
    segmented_track_style, sidebar_item_style, subtle_rule_style, tooltip_style,
};
use crate::widgets::focus::{FocusRing, focusable_button, focusable_button_with_radius};

pub const CAPTION_TARGET_SIZE: f32 = 28.0;
/// macOS traffic-light geometry: 12 px dots on a 20 px centre pitch (8 px visible gap).
pub const TRAFFIC_DOT_SIZE: f32 = 12.0;
pub const TRAFFIC_DOT_PITCH: f32 = 20.0;
/// Distance from the window's left edge to the first dot's left edge, shared by all placements.
pub const TRAFFIC_LEADING_INSET: f32 = 20.0;

/// Critically damped Apple-style spring curve used for hover lift, HUD entrances, and switches.
pub fn apple_spring_easing() -> Easing {
    Easing::Custom(|t| {
        let clamped = t.clamp(0.0, 1.0);
        if clamped >= 1.0 {
            1.0
        } else {
            1.0 - (-6.5 * clamped).exp() * (2.8 * clamped).cos()
        }
    })
}

/// Fill used for all three dots while the window is inactive (macOS greys them out).
const TRAFFIC_INACTIVE: Color = Color::from_rgb(0.30, 0.30, 0.32);

/// Left padding a caller adds before the traffic lights so the first dot's left edge lands at
/// [`TRAFFIC_LEADING_INSET`] from the window edge. `parent_leading` is the horizontal space the
/// enclosing containers already occupy left of the controls.
pub fn traffic_lights_leading_pad(parent_leading: f32) -> f32 {
    let dot_inset_in_target = (TRAFFIC_DOT_PITCH - TRAFFIC_DOT_SIZE) / 2.0;
    (TRAFFIC_LEADING_INSET - dot_inset_in_target - parent_leading).max(0.0)
}

/// Interactive macOS-style Close / Minimize / Zoom traffic lights.
///
/// Matches macOS: 12 px dots on a 20 px pitch, glyphs hidden until the pointer enters the group
/// (then all three show together), and grey dots while the window is inactive. Each dot keeps a
/// full-height hit target and a stable focus id for keyboard activation.
#[allow(clippy::too_many_arguments)]
pub fn traffic_lights<'a, Message: Clone + 'a>(
    hovered: bool,
    window_active: bool,
    maximized: bool,
    parent_leading: f32,
    on_hover_change: impl Fn(bool) -> Message + 'a,
    on_close: Message,
    on_minimize: Message,
    on_maximize: Message,
) -> Element<'a, Message> {
    // macOS keeps the colours while the pointer is over an inactive window's controls.
    let colored = window_active || hovered;
    let dot = |id, fill: Color, glyph: Icon, glyph_color: Color, label: &'a str, msg: Message| {
        let fill = if colored { fill } else { TRAFFIC_INACTIVE };
        let glyph_el: Element<'a, Message> = if hovered {
            icon(glyph, 8.0, glyph_color)
        } else {
            Space::new()
                .width(Length::Fixed(8.0))
                .height(Length::Fixed(8.0))
                .into()
        };
        let circle = container(glyph_el)
            .center_x(TRAFFIC_DOT_SIZE)
            .center_y(TRAFFIC_DOT_SIZE)
            .style(move |_| container::Style {
                background: Some(Background::Color(fill)),
                border: Border {
                    radius: 999.0.into(),
                    width: 0.5,
                    color: Color {
                        a: 0.25,
                        ..Color::BLACK
                    },
                },
                ..Default::default()
            });

        let control = focusable_button_with_radius(
            Id::new(id),
            button(
                container(circle)
                    .center_x(TRAFFIC_DOT_PITCH)
                    .center_y(CAPTION_TARGET_SIZE),
            )
            .padding(0)
            .style(|_, _| button::Style::default()),
            Some(msg),
            999.0,
        );
        let tip: Element<'a, Message> = tooltip(
            control,
            container(text(label).size(12).color(palette::TEXT_PRIMARY))
                .padding([6, 10])
                .style(tooltip_style()),
            tooltip::Position::Bottom,
        )
        .into();
        tip
    };

    let (zoom_glyph, zoom_label) = if maximized {
        (Icon::TrafficRestore, "Restore window")
    } else {
        (Icon::TrafficZoom, "Maximize window")
    };
    let group = row![
        dot(
            "window-close",
            palette::TRAFFIC_CLOSE,
            Icon::TrafficClose,
            Color::from_rgb8(0x4D, 0x00, 0x00),
            "Close window",
            on_close
        ),
        dot(
            "window-minimize",
            palette::TRAFFIC_MIN,
            Icon::TrafficMinimize,
            Color::from_rgb8(0x99, 0x57, 0x00),
            "Minimize window",
            on_minimize
        ),
        dot(
            "window-maximize",
            palette::TRAFFIC_MAX,
            zoom_glyph,
            Color::from_rgb8(0x00, 0x65, 0x00),
            zoom_label,
            on_maximize
        ),
    ]
    .spacing(0)
    .align_y(Alignment::Center);

    // The leading pad sits outside the hover region so only the dots reveal the glyphs.
    row![
        Space::new().width(Length::Fixed(traffic_lights_leading_pad(parent_leading))),
        mouse_area(group)
            .on_enter(on_hover_change(true))
            .on_exit(on_hover_change(false))
            .interaction(mouse::Interaction::Pointer),
    ]
    .align_y(Alignment::Center)
    .into()
}

/// Wraps top toolbar empty regions so dragging moves the undecorated glass window and double-click toggles maximize.
pub fn window_drag_bar<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    on_drag: Message,
    on_double_click: Message,
) -> Element<'a, Message> {
    mouse_area(content)
        .on_press(on_drag)
        .on_double_click(on_double_click)
        .into()
}

/// Outer `5px` resize edges for undecorated macOS-style window mode.
pub fn window_resize_handles<Message: Clone + 'static>(
    on_resize: fn(window::Direction) -> Message,
) -> Element<'static, Message> {
    let edge = 5.0;
    let strip_n = mouse_area(Space::new().width(Length::Fill).height(edge))
        .on_press(on_resize(window::Direction::North))
        .interaction(mouse::Interaction::ResizingVertically);
    let strip_s = mouse_area(Space::new().width(Length::Fill).height(edge))
        .on_press(on_resize(window::Direction::South))
        .interaction(mouse::Interaction::ResizingVertically);
    let strip_w = mouse_area(Space::new().width(edge).height(Length::Fill))
        .on_press(on_resize(window::Direction::West))
        .interaction(mouse::Interaction::ResizingHorizontally);
    let strip_e = mouse_area(Space::new().width(edge).height(Length::Fill))
        .on_press(on_resize(window::Direction::East))
        .interaction(mouse::Interaction::ResizingHorizontally);

    let corners_top = row![
        mouse_area(Space::new().width(edge * 2.0).height(edge))
            .on_press(on_resize(window::Direction::NorthWest))
            .interaction(mouse::Interaction::ResizingDiagonallyDown),
        strip_n,
        mouse_area(Space::new().width(edge * 2.0).height(edge))
            .on_press(on_resize(window::Direction::NorthEast))
            .interaction(mouse::Interaction::ResizingDiagonallyUp),
    ];
    let corners_bottom = row![
        mouse_area(Space::new().width(edge * 2.0).height(edge))
            .on_press(on_resize(window::Direction::SouthWest))
            .interaction(mouse::Interaction::ResizingDiagonallyUp),
        strip_s,
        mouse_area(Space::new().width(edge * 2.0).height(edge))
            .on_press(on_resize(window::Direction::SouthEast))
            .interaction(mouse::Interaction::ResizingDiagonallyDown),
    ];

    column![
        corners_top,
        row![strip_w, Space::new().width(Length::Fill), strip_e].height(Length::Fill),
        corners_bottom,
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

pub struct SegmentedItem<'a, Message> {
    pub id: Id,
    pub label: &'a str,
    pub icon: Option<Icon>,
    pub active: bool,
    pub message: Message,
}

/// Recessed Apple capsule track containing elevated active pills.
pub fn segmented_control<'a, Message: Clone + 'a>(
    items: Vec<SegmentedItem<'a, Message>>,
    compact: bool,
) -> Element<'a, Message> {
    let pad = if compact { [5, 10] } else { [6, 12] };
    let text_size = if compact { 12 } else { 13 };
    let mut r = row![].spacing(3).align_y(Alignment::Center);
    for item in items {
        let color = if item.active {
            palette::TEXT_PRIMARY
        } else {
            palette::TEXT_SECONDARY
        };
        let label_el = text(item.label).size(text_size).font(if item.active {
            FONT_SEMIBOLD
        } else {
            FONT_MEDIUM
        });
        let inner: Element<'a, Message> = if let Some(glyph) = item.icon {
            row![icon(glyph, 14.0, color), label_el]
                .spacing(6)
                .align_y(Alignment::Center)
                .into()
        } else {
            label_el.into()
        };
        let btn = button(inner)
            .padding(pad)
            .style(segmented_item_style(item.active));
        r = r.push(focusable_button_with_radius(
            item.id,
            btn,
            Some(item.message),
            7.0,
        ));
    }

    container(r)
        .padding(3)
        .style(segmented_track_style())
        .into()
}

/// macOS Source-List sidebar row with leading SF-style icon, label, and optional trailing count pill.
pub fn sidebar_nav_item<'a, Message: Clone + 'a>(
    id: Id,
    glyph: Icon,
    label: &'a str,
    badge: Option<String>,
    active: bool,
    message: Message,
) -> Element<'a, Message> {
    let icon_color = if active {
        palette::ACCENT
    } else {
        palette::TEXT_SECONDARY
    };
    let mut row_el = row![
        icon(glyph, 16.0, icon_color),
        text(label)
            .size(13)
            .font(if active { FONT_SEMIBOLD } else { FONT_MEDIUM })
            .color(if active {
                palette::TEXT_PRIMARY
            } else {
                palette::TEXT_SECONDARY
            })
            .width(Length::Fill),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if let Some(count) = badge {
        row_el = row_el.push(
            container(
                text(count)
                    .size(11)
                    .font(FONT_MONO)
                    .color(palette::TEXT_SECONDARY),
            )
            .padding([2, 7])
            .style(|_| container::Style {
                background: Some(Background::Color(Color {
                    a: 0.08,
                    ..Color::WHITE
                })),
                border: Border {
                    radius: 999.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            }),
        );
    }

    focusable_button_with_radius(
        id,
        button(row_el)
            .padding([8, 10])
            .width(Length::Fill)
            .style(sidebar_item_style(active)),
        Some(message),
        8.0,
    )
}

/// Toolbar Apple Photos zoom slider pill (`220px..=540px` target tile width).
pub fn zoom_slider_pill<'a, Message: Clone + 'a>(
    current_px: u16,
    on_change: impl Fn(u16) -> Message + 'a,
) -> Element<'a, Message> {
    let decrease = on_change(current_px.saturating_sub(10).max(MIN_TILE_TARGET_WIDTH_PX));
    let increase = on_change(current_px.saturating_add(10).min(MAX_TILE_TARGET_WIDTH_PX));
    let slider_el = FocusRing::new(
        Id::new("gallery-zoom-slider"),
        slider(
            MIN_TILE_TARGET_WIDTH_PX..=MAX_TILE_TARGET_WIDTH_PX,
            current_px,
            on_change,
        )
        .step(10u16)
        .width(Length::Fixed(92.0))
        .height(24)
        .style(apple_slider_style()),
    )
    .focus_on_click(true)
    .on_arrow_adjust(decrease, increase);

    let pill = container(
        row![
            icon(Icon::ZoomOut, 13.0, palette::TEXT_SECONDARY),
            slider_el,
            icon(Icon::ZoomIn, 13.0, palette::TEXT_SECONDARY),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([5, 10])
    .style(|_| container::Style {
        background: Some(Background::Color(palette::TRACK_RECESSED)),
        border: Border {
            radius: 999.0.into(),
            width: 1.0,
            color: palette::BORDER_SUBTLE,
        },
        ..Default::default()
    });

    tooltip(
        pill,
        container(
            text(format!("Tile size: {current_px}px (Ctrl + Scroll)"))
                .size(12)
                .color(palette::TEXT_PRIMARY),
        )
        .padding([6, 10])
        .style(tooltip_style()),
        tooltip::Position::Bottom,
    )
    .into()
}

/// Visual macOS keyboard shortcut cap (`Ctrl K`, `Space`, etc.).
pub fn keycap_badge<'a, Message: 'a>(label: &'a str) -> Element<'a, Message> {
    container(
        text(label)
            .size(11)
            .font(FONT_MONO)
            .color(palette::TEXT_SECONDARY),
    )
    .padding([2, 6])
    .style(|_| container::Style {
        background: Some(Background::Color(palette::TRACK_RECESSED)),
        border: Border {
            radius: 5.0.into(),
            width: 1.0,
            color: palette::BORDER_SUBTLE,
        },
        ..Default::default()
    })
    .into()
}

/// Small bento stat cell for Detail & Inspector metadata grids.
pub fn bento_stat_tile<'a, Message: 'a>(
    label: &'a str,
    value: String,
    mono: bool,
) -> Element<'a, Message> {
    container(
        column![
            text(label)
                .size(11)
                .font(FONT_MEDIUM)
                .color(palette::TEXT_SECONDARY),
            text(value)
                .size(14)
                .font(if mono { FONT_MONO } else { FONT_SEMIBOLD })
                .color(palette::TEXT_PRIMARY),
        ]
        .spacing(3),
    )
    .padding([10, 12])
    .width(Length::Fill)
    .style(|_| container::Style {
        background: Some(Background::Color(palette::TRACK_RECESSED)),
        border: Border {
            radius: 10.0.into(),
            width: 1.0,
            color: palette::BORDER_SUBTLE,
        },
        ..Default::default()
    })
    .into()
}

/// macOS System Settings grouped inset container with subtle horizontal hairlines between rows.
pub fn settings_group<'a, Message: 'a>(
    title: &'a str,
    subtitle: Option<&'a str>,
    rows: Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let mut header = column![
        text(title)
            .size(15)
            .font(FONT_SEMIBOLD)
            .color(palette::TEXT_PRIMARY),
    ]
    .spacing(3);
    if let Some(sub) = subtitle {
        header = header.push(text(sub).size(12).color(palette::TEXT_SECONDARY));
    }

    let mut body = column![].spacing(0);
    let last = rows.len().saturating_sub(1);
    for (idx, row_el) in rows.into_iter().enumerate() {
        body = body.push(container(row_el).padding([12, 14]).width(Length::Fill));
        if idx < last {
            body = body.push(
                container(rule::horizontal(1).style(subtle_rule_style()))
                    .padding([0, 14])
                    .width(Length::Fill),
            );
        }
    }

    column![
        container(header).padding([0, 4]),
        container(body)
            .width(Length::Fill)
            .style(bento_card_style()),
    ]
    .spacing(8)
    .width(Length::Fill)
    .into()
}

/// Standard left-label + right-control row inside [`settings_group`].
pub fn settings_row<'a, Message: 'a>(
    title: &'a str,
    subtitle: Option<&'a str>,
    trailing: Element<'a, Message>,
) -> Element<'a, Message> {
    let mut left = column![
        text(title)
            .size(13)
            .font(FONT_MEDIUM)
            .color(palette::TEXT_PRIMARY),
    ]
    .spacing(2)
    .width(Length::Fill);
    if let Some(sub) = subtitle {
        left = left.push(text(sub).size(12).color(palette::TEXT_SECONDARY));
    }
    row![left, trailing]
        .spacing(16)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}

/// Clean Apple disclosure row replacing dead disabled buttons for official-API gaps.
pub fn handoff_disclosure_row<'a, Message: Clone + 'a>(
    focus_id: Id,
    title: &'a str,
    explanation: &'a str,
    action_label: &'a str,
    on_press: Message,
) -> Element<'a, Message> {
    let btn = button(
        row![
            text(action_label).size(12).font(FONT_MEDIUM),
            icon(Icon::ExternalLink, 13.0, palette::TEXT_PRIMARY),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([6, 12])
    .style(pill_button_style(false));

    row![
        column![
            text(title)
                .size(13)
                .font(FONT_MEDIUM)
                .color(palette::TEXT_PRIMARY),
            text(explanation).size(11).color(palette::TEXT_SECONDARY),
        ]
        .spacing(2)
        .width(Length::Fill),
        focusable_button(focus_id, btn, Some(on_press)),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudLevel {
    Info,
    Warning,
    Error,
}

/// Floating zero-CLS Dynamic Island status pill layered inside the root `stack!`.
pub fn dynamic_island_hud<'a, Message: Clone + 'a>(
    level: HudLevel,
    message: &'a str,
    dismiss_id: Id,
    on_dismiss: Message,
    alpha: f32,
) -> Element<'a, Message> {
    let alpha = alpha.clamp(0.0, 1.0);
    let fade = move |c: Color| Color {
        a: c.a * alpha,
        ..c
    };
    let (glyph, tint) = match level {
        HudLevel::Info => (Icon::Check, palette::SUCCESS),
        HudLevel::Warning => (Icon::WifiOff, palette::WARNING),
        HudLevel::Error => (Icon::Close, palette::ERROR_TEXT),
    };

    let close_btn = focusable_button_with_radius(
        dismiss_id,
        button(icon(Icon::Close, 13.0, fade(palette::TEXT_SECONDARY)))
            .padding(6)
            .style(ghost_icon_button_style(false)),
        Some(on_dismiss),
        999.0,
    );

    let pill = container(
        row![
            icon(glyph, 15.0, fade(tint)),
            text(message)
                .size(13)
                .font(FONT_MEDIUM)
                .color(fade(palette::TEXT_PRIMARY)),
            close_btn,
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding([8, 14])
    .max_width(680.0)
    .style(move |_| {
        let mut style = hud_pill_style()(&crate::theme::wallora_theme());
        style.background = style.background.map(|bg| match bg {
            Background::Color(c) => Background::Color(fade(c)),
            other => other,
        });
        style.border.color = fade(Color { a: 0.45, ..tint });
        style.shadow = Shadow {
            color: fade(Color {
                a: 0.50,
                ..Color::BLACK
            }),
            offset: Vector::new(0.0, 10.0),
            blur_radius: 26.0,
        };
        style
    });

    container(iced::widget::opaque(pill))
        .width(Length::Fill)
        .padding([12, 16])
        .center_x(Length::Fill)
        .into()
}

/// Standard toolbar icon+optional label button styled with Apple ghost hover highlight.
pub fn toolbar_icon_button<'a, Message: Clone + 'a>(
    id: Id,
    glyph: Icon,
    tip: &'a str,
    active: bool,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let color = if active {
        palette::ACCENT
    } else {
        palette::TEXT_PRIMARY
    };
    let btn = focusable_button_with_radius(
        id,
        button(icon(glyph, 16.0, color))
            .padding([7, 9])
            .style(ghost_icon_button_style(active)),
        on_press,
        8.0,
    );
    tooltip(
        btn,
        container(text(tip).size(12).color(palette::TEXT_PRIMARY))
            .padding([6, 10])
            .style(tooltip_style()),
        tooltip::Position::Bottom,
    )
    .into()
}

pub fn toolbar_pill_button<'a, Message: Clone + 'a>(
    id: Id,
    glyph: Icon,
    label: &'a str,
    active: bool,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let color = if active {
        palette::ACCENT
    } else {
        palette::TEXT_PRIMARY
    };
    let btn = button(
        row![
            icon(glyph, 14.0, color),
            text(label)
                .size(12)
                .font(FONT_MEDIUM)
                .color(palette::TEXT_PRIMARY),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([6, 11])
    .style(pill_button_style(active));
    focusable_button_with_radius(id, btn, on_press, 9.0)
}

#[allow(dead_code)]
pub fn regular_font() -> iced::Font {
    FONT_REGULAR
}
