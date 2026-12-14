use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::svg;
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget};
use iced::animation::Easing;
use iced::widget::{
    Id, Space, button, column, container, mouse_area, row, rule, slider, text, tooltip,
};
use iced::{
    Alignment, Background, Border, Color, Element, Event, Length, Rectangle, Shadow, Size,
    keyboard, mouse, touch, window,
};
use wallora_core::domain::{MAX_TILE_TARGET_WIDTH_PX, MIN_TILE_TARGET_WIDTH_PX};

use crate::icons::{Icon, icon};
use crate::theme::{
    FONT_MEDIUM, FONT_REGULAR, FONT_SEMIBOLD, apple_slider_style, bento_card_style, font_for_size,
    ghost_icon_button_style, glass, palette, pill_button_style, recessed_style,
    segmented_item_style, segmented_track_style, sidebar_item_style, subtle_rule_style,
    tooltip_style,
};
use crate::widgets::focus::{FocusRing, focusable_button_with_radius};
use crate::widgets::glass_shader::{GlassCtx, glass_panel};

pub const CAPTION_TARGET_SIZE: f32 = 28.0;
/// macOS Tahoe traffic-light geometry: 14 px discs on a 23 px centre pitch (9 px visible gap).
pub const TRAFFIC_DOT_SIZE: f32 = 14.0;
pub const TRAFFIC_DOT_PITCH: f32 = 23.0;
/// Width of one disc's rim (a hue-shifted opaque ring, not a shadow).
const TRAFFIC_RIM_WIDTH: f32 = 0.5;
/// Native `(bar height, disc left inset)` samples for title-only, compact and unified toolbars.
const TRAFFIC_INSET_SAMPLES: [(f32, f32); 3] = [(32.0, 9.0), (40.0, 12.0), (52.0, 19.0)];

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

/// Distance from the window's left edge to the first disc's left edge for a title bar of
/// `bar_height`, interpolated between the native samples (32 -> 9, 40 -> 12, 52 -> 19) and rounded
/// to a whole pixel so the discs stay crisp.
pub fn traffic_leading_inset(bar_height: f32) -> f32 {
    let [first, mid, last] = TRAFFIC_INSET_SAMPLES;
    let (low, high) = if bar_height <= mid.0 {
        (first, mid)
    } else {
        (mid, last)
    };
    let t = ((bar_height - low.0) / (high.0 - low.0)).clamp(0.0, 1.0);
    (low.1 + (high.1 - low.1) * t).round()
}

/// Where the lights sit: the title bar they are centred in and the space already left of them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrafficPlacement {
    /// Full height of the bar the discs are vertically centred in.
    pub bar_height: f32,
    /// Horizontal space the enclosing containers already occupy left of the controls.
    pub parent_leading: f32,
}

/// Left padding a caller adds before the traffic lights so the first disc's left edge lands at
/// [`traffic_leading_inset`] from the window edge.
pub fn traffic_lights_leading_pad(placement: TrafficPlacement) -> f32 {
    let disc_inset_in_target = (TRAFFIC_DOT_PITCH - TRAFFIC_DOT_SIZE) / 2.0;
    (traffic_leading_inset(placement.bar_height) - disc_inset_in_target - placement.parent_leading)
        .max(0.0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrafficKind {
    Close,
    Minimize,
    Zoom,
}

/// The three colours one disc is drawn with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrafficSwatch {
    pub fill: Color,
    pub rim: Color,
    pub glyph: Color,
}

const TRAFFIC_INACTIVE_SWATCH: TrafficSwatch = TrafficSwatch {
    fill: palette::TRAFFIC_INACTIVE,
    rim: palette::TRAFFIC_INACTIVE_RIM,
    glyph: palette::TRAFFIC_INACTIVE_RIM,
};

impl TrafficKind {
    pub fn active_swatch(self) -> TrafficSwatch {
        match self {
            Self::Close => TrafficSwatch {
                fill: palette::TRAFFIC_CLOSE,
                rim: palette::TRAFFIC_CLOSE_RIM,
                glyph: palette::TRAFFIC_CLOSE_GLYPH,
            },
            Self::Minimize => TrafficSwatch {
                fill: palette::TRAFFIC_MIN,
                rim: palette::TRAFFIC_MIN_RIM,
                glyph: palette::TRAFFIC_MIN_GLYPH,
            },
            Self::Zoom => TrafficSwatch {
                fill: palette::TRAFFIC_MAX,
                rim: palette::TRAFFIC_MAX_RIM,
                glyph: palette::TRAFFIC_MAX_GLYPH,
            },
        }
    }

    pub fn pressed_swatch(self) -> TrafficSwatch {
        match self {
            Self::Close => TrafficSwatch {
                fill: palette::TRAFFIC_CLOSE_PRESSED,
                rim: palette::TRAFFIC_CLOSE_PRESSED_RIM,
                glyph: palette::TRAFFIC_CLOSE_PRESSED_GLYPH,
            },
            Self::Minimize => TrafficSwatch {
                fill: palette::TRAFFIC_MIN_PRESSED,
                rim: palette::TRAFFIC_MIN_PRESSED_RIM,
                glyph: palette::TRAFFIC_MIN_PRESSED_GLYPH,
            },
            Self::Zoom => TrafficSwatch {
                fill: palette::TRAFFIC_MAX_PRESSED,
                rim: palette::TRAFFIC_MAX_PRESSED_RIM,
                glyph: palette::TRAFFIC_MAX_PRESSED_GLYPH,
            },
        }
    }
}

/// What the pointer, keyboard and window are doing to one disc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrafficDotState {
    /// The window is the active window.
    pub window_active: bool,
    /// The pointer is anywhere over the group of three.
    pub group_hovered: bool,
    /// The primary button is down on this disc with the pointer still over it.
    pub pressed: bool,
    pub enabled: bool,
    /// Alt (macOS Option) is held.
    pub alt_held: bool,
    pub maximized: bool,
}

/// Resolved look of one disc: colours plus the glyph, if one is visible.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrafficAppearance {
    pub swatch: TrafficSwatch,
    pub glyph: Option<Icon>,
}

/// Pure appearance rules, mirroring AppKit: discs are grey while the window is inactive or the
/// control is disabled, the pointer over the group colours all three and reveals every glyph
/// (also in an inactive window), and a pressed disc darkens while keeping its glyph.
pub fn traffic_appearance(kind: TrafficKind, state: TrafficDotState) -> TrafficAppearance {
    if !state.enabled {
        return TrafficAppearance {
            swatch: TRAFFIC_INACTIVE_SWATCH,
            glyph: None,
        };
    }
    let engaged = state.group_hovered || state.pressed;
    let swatch = if state.pressed {
        kind.pressed_swatch()
    } else if state.window_active || engaged {
        kind.active_swatch()
    } else {
        TRAFFIC_INACTIVE_SWATCH
    };
    let glyph = engaged.then_some(match kind {
        TrafficKind::Close => Icon::TrafficClose,
        TrafficKind::Minimize => Icon::TrafficMinimize,
        // Alt turns "enter full screen" into "zoom window" (a plus); a maximized window keeps
        // its restore glyph.
        TrafficKind::Zoom if state.maximized => Icon::TrafficRestore,
        TrafficKind::Zoom if state.alt_held => Icon::TrafficPlus,
        TrafficKind::Zoom => Icon::TrafficZoom,
    });
    TrafficAppearance { swatch, glyph }
}

#[derive(Default)]
struct TrafficDotWidgetState {
    pressed: bool,
    alt_held: bool,
}

/// One macOS window-control disc. It owns its drawing so the pressed state can darken the disc,
/// keeps a full-pitch hit target, and shows the native arrow cursor.
struct TrafficDot<'a, Message> {
    kind: TrafficKind,
    label: &'a str,
    window_active: bool,
    group_hovered: bool,
    maximized: bool,
    on_press: Option<Message>,
    snap: Option<(&'a wallora_windows::SnapLayout, f32)>,
}

impl<'a, Message: Clone + 'a> Widget<Message, iced::Theme, iced::Renderer>
    for TrafficDot<'a, Message>
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<TrafficDotWidgetState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(TrafficDotWidgetState::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(
            Length::Fixed(TRAFFIC_DOT_PITCH),
            Length::Fixed(CAPTION_TARGET_SIZE),
        )
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::atomic(
            limits,
            Length::Fixed(TRAFFIC_DOT_PITCH),
            Length::Fixed(CAPTION_TARGET_SIZE),
        )
    }

    fn operate(
        &mut self,
        _tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        // The label is the control's accessible name; there is no hover tooltip, like AppKit.
        operation.text(None, layout.bounds(), self.label);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<TrafficDotWidgetState>();
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                if state.alt_held != modifiers.alt() {
                    state.alt_held = modifiers.alt();
                    shell.request_redraw();
                }
            }
            Event::Window(window::Event::Unfocused) => {
                if state.alt_held || state.pressed {
                    state.alt_held = false;
                    state.pressed = false;
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. })
                if self.on_press.is_some()
                    && !shell.is_event_captured()
                    && cursor.is_over(layout.bounds()) =>
            {
                state.pressed = true;
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. })
                if state.pressed =>
            {
                state.pressed = false;
                if cursor.is_over(layout.bounds())
                    && let Some(message) = &self.on_press
                {
                    shell.publish(message.clone());
                }
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Touch(touch::Event::FingerLost { .. }) if state.pressed => {
                state.pressed = false;
                shell.request_redraw();
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<TrafficDotWidgetState>();
        let area = layout.bounds();
        if let Some((snap, scale)) = self.snap {
            snap.set_zoom_bounds([area.x, area.y, area.width, area.height], scale);
        }
        let mut appearance = traffic_appearance(
            self.kind,
            TrafficDotState {
                window_active: self.window_active,
                group_hovered: self.group_hovered,
                pressed: state.pressed && cursor.is_over(area),
                enabled: self.on_press.is_some(),
                alt_held: state.alt_held,
                maximized: self.maximized,
            },
        );
        let hc = crate::theme::is_high_contrast(theme);
        if hc {
            use crate::theme::hc;
            let enabled = self.on_press.is_some();
            let outline = if enabled { hc::TEXT } else { hc::DISABLED };
            let hot = enabled && (self.group_hovered || state.pressed);
            appearance.swatch = TrafficSwatch {
                fill: if hot { hc::HIGHLIGHT } else { hc::FACE },
                rim: outline,
                glyph: if hot { hc::HIGHLIGHT_TEXT } else { outline },
            };
            if appearance.glyph.is_none() {
                appearance.glyph = Some(match self.kind {
                    TrafficKind::Close => Icon::TrafficClose,
                    TrafficKind::Minimize => Icon::TrafficMinimize,
                    TrafficKind::Zoom if self.maximized => Icon::TrafficRestore,
                    TrafficKind::Zoom => Icon::TrafficZoom,
                });
            }
        }
        let disc = traffic_disc_bounds(area);
        renderer::Renderer::fill_quad(
            renderer,
            renderer::Quad {
                bounds: disc,
                border: Border {
                    radius: (TRAFFIC_DOT_SIZE / 2.0).into(),
                    width: if hc { 2.0 } else { TRAFFIC_RIM_WIDTH },
                    color: appearance.swatch.rim,
                },
                shadow: Shadow::default(),
                snap: true,
            },
            Background::Color(appearance.swatch.fill),
        );
        if let Some(glyph) = appearance.glyph {
            svg::Renderer::draw_svg(
                renderer,
                svg::Svg::new(svg::Handle::from_memory(glyph.svg_bytes()))
                    .color(appearance.swatch.glyph),
                disc,
                disc,
            );
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        // Native window controls keep the arrow cursor.
        mouse::Interaction::default()
    }
}

/// The visible disc inside a hit target, snapped to whole logical pixels so the disc and its
/// glyph stay on the pixel grid at 100% scale.
fn traffic_disc_bounds(area: Rectangle) -> Rectangle {
    Rectangle {
        x: (area.x + (area.width - TRAFFIC_DOT_SIZE) / 2.0).round(),
        y: (area.y + (area.height - TRAFFIC_DOT_SIZE) / 2.0).round(),
        width: TRAFFIC_DOT_SIZE,
        height: TRAFFIC_DOT_SIZE,
    }
}

impl<'a, Message: Clone + 'a> From<TrafficDot<'a, Message>> for Element<'a, Message> {
    fn from(dot: TrafficDot<'a, Message>) -> Self {
        Element::new(dot)
    }
}

/// Interactive macOS-style Close / Minimize / Zoom traffic lights.
///
/// Flat 14 px discs on a 23 px pitch with opaque hue-shifted 0.5 px rims. Glyphs stay hidden
/// until the pointer enters the group (then all three show together), a pressed disc darkens,
/// and the discs turn grey while the window is inactive. Each disc keeps a full-height hit
/// target, a stable focus id, a circular focus ring, the arrow cursor and no tooltip.
/// `on_maximize` of `None` greys the zoom disc out and removes it from the tab order.
#[allow(clippy::too_many_arguments)]
pub fn traffic_lights<'a, Message: Clone + 'a>(
    hovered: bool,
    window_active: bool,
    maximized: bool,
    placement: TrafficPlacement,
    on_hover_change: impl Fn(bool) -> Message + 'a,
    on_close: Message,
    on_minimize: Message,
    on_maximize: Option<Message>,
    snap: Option<(&'a wallora_windows::SnapLayout, f32)>,
) -> Element<'a, Message> {
    let dot = |id: &'static str,
               kind: TrafficKind,
               label: &'a str,
               msg: Option<Message>|
     -> Element<'a, Message> {
        FocusRing::new(
            Id::new(id),
            TrafficDot {
                kind,
                label,
                window_active,
                group_hovered: hovered,
                maximized,
                on_press: msg.clone(),
                snap: snap.filter(|_| kind == TrafficKind::Zoom && msg.is_some()),
            },
        )
        .on_activate_maybe(msg)
        .circle(TRAFFIC_DOT_SIZE)
        .into()
    };

    let zoom_label = if maximized {
        "Restore window"
    } else {
        "Maximize window"
    };
    let group = row![
        dot(
            "window-close",
            TrafficKind::Close,
            "Close window",
            Some(on_close)
        ),
        dot(
            "window-minimize",
            TrafficKind::Minimize,
            "Minimize window",
            Some(on_minimize)
        ),
        dot(
            "window-maximize",
            TrafficKind::Zoom,
            zoom_label,
            on_maximize
        ),
    ]
    .spacing(0)
    .align_y(Alignment::Center);

    // The leading pad sits outside the hover region so only the discs reveal the glyphs.
    row![
        Space::new().width(Length::Fixed(traffic_lights_leading_pad(placement))),
        mouse_area(group)
            .on_enter(on_hover_change(true))
            .on_exit(on_hover_change(false)),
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

/// Draw with the parent button's resolved foreground, including hover and disabled states.
pub fn button_glyph<'a, Message: 'a>(glyph: Icon, size: f32) -> Element<'a, Message> {
    Element::new(ButtonGlyph {
        glyph,
        size,
        alpha: 1.0,
    })
}

struct ButtonGlyph {
    glyph: Icon,
    size: f32,
    alpha: f32,
}
impl<Message> Widget<Message, iced::Theme, iced::Renderer> for ButtonGlyph {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.size), Length::Fixed(self.size))
    }
    fn layout(
        &mut self,
        _: &mut Tree,
        _: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::atomic(limits, Length::Fixed(self.size), Length::Fixed(self.size))
    }
    fn draw(
        &self,
        _: &Tree,
        renderer: &mut iced::Renderer,
        _: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if let Some(clip) = bounds.intersection(viewport) {
            let ink = Color {
                a: style.text_color.a * self.alpha,
                ..style.text_color
            };
            svg::Renderer::draw_svg(
                renderer,
                svg::Svg::new(svg::Handle::from_memory(self.glyph.svg_bytes())).color(ink),
                bounds,
                clip,
            );
        }
    }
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
    let text_size: u32 = if compact { 12 } else { 13 };
    let mut r = row![].spacing(3).align_y(Alignment::Center);
    for item in items {
        let label_el = text(item.label).size(text_size).font(font_for_size(
            text_size,
            if item.active {
                FONT_SEMIBOLD
            } else {
                FONT_MEDIUM
            },
        ));
        let inner: Element<'a, Message> = if let Some(glyph) = item.icon {
            row![button_glyph(glyph, 14.0), label_el]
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
    let mut row_el = row![
        button_glyph(glyph, 16.0),
        text(label)
            .size(13)
            .font(if active { FONT_SEMIBOLD } else { FONT_MEDIUM })
            .width(Length::Fill),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if let Some(count) = badge {
        row_el = row_el.push(
            container(text(count).size(11).font(FONT_SEMIBOLD))
                .padding([2, 7])
                .style(|theme| {
                    if crate::theme::is_high_contrast(theme) {
                        container::Style::default()
                    } else {
                        container::Style {
                            background: Some(Background::Color(Color {
                                a: 0.08,
                                ..Color::WHITE
                            })),
                            border: Border {
                                radius: 999.0.into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        }
                    }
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

/// Both Settings and View use the same order, labels, and actions.
pub fn thumbnail_framing_control<'a, Message: Clone + 'a>(
    cover: bool,
    fill_id: Id,
    fit_id: Id,
    on_change: impl Fn(bool) -> Message,
) -> Element<'a, Message> {
    segmented_control(
        [
            (true, "Fill", Icon::AspectFill, fill_id),
            (false, "Fit", Icon::AspectFit, fit_id),
        ]
        .into_iter()
        .map(|(fill, label, icon, id)| SegmentedItem {
            id,
            label,
            icon: Some(icon),
            active: cover == fill,
            message: on_change(fill),
        })
        .collect(),
        true,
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
    .style(recessed_style(999.0));

    tooltip(
        pill,
        container(
            text(format!("Tile size: {current_px}px (Ctrl + Scroll)"))
                .size(12)
                .font(FONT_SEMIBOLD)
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
            .font(FONT_SEMIBOLD)
            .style(|theme| text::Style {
                color: Some(if crate::theme::is_high_contrast(theme) {
                    crate::theme::hc::TEXT
                } else {
                    palette::TEXT_SECONDARY
                }),
            }),
    )
    .padding([2, 6])
    .style(recessed_style(5.0))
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
        header = header.push(
            text(sub)
                .size(12)
                .font(FONT_SEMIBOLD)
                .color(palette::TEXT_SECONDARY),
        );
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

/// Clean Apple disclosure row replacing dead disabled buttons for official-API gaps.
pub fn handoff_disclosure_row<'a, Message: Clone + 'a>(
    focus_id: Id,
    title: &'a str,
    explanation: &'a str,
    action_label: &'a str,
    on_press: Message,
) -> Element<'a, Message> {
    row![
        handoff_copy(title, explanation),
        focusable_button_with_radius(
            focus_id,
            handoff_button(action_label),
            Some(on_press),
            999.0
        ),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

/// Same disclosure for narrow columns: the action sits under the copy instead of squeezing it.
pub fn handoff_disclosure_stacked<'a, Message: Clone + 'a>(
    focus_id: Id,
    title: &'a str,
    explanation: &'a str,
    action_label: &'a str,
    on_press: Message,
) -> Element<'a, Message> {
    column![
        handoff_copy(title, explanation),
        focusable_button_with_radius(
            focus_id,
            handoff_button(action_label),
            Some(on_press),
            999.0
        ),
    ]
    .spacing(10)
    .align_x(Alignment::Start)
    .width(Length::Fill)
    .into()
}

fn handoff_copy<'a, Message: 'a>(title: &'a str, explanation: &'a str) -> Element<'a, Message> {
    column![
        text(title)
            .size(13)
            .font(FONT_MEDIUM)
            .color(palette::TEXT_PRIMARY),
        text(explanation)
            .size(11)
            .font(FONT_SEMIBOLD)
            .color(palette::TEXT_SECONDARY),
    ]
    .spacing(2)
    .width(Length::Fill)
    .into()
}

fn handoff_button<'a, Message: 'a>(action_label: &'a str) -> iced::widget::Button<'a, Message> {
    button(
        row![
            text(action_label).size(12).font(FONT_SEMIBOLD),
            button_glyph(Icon::ExternalLink, 13.0),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([6, 12])
    .style(pill_button_style(false))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudLevel {
    Info,
    Warning,
    Error,
}

/// Floating zero-CLS Dynamic Island status pill layered inside the root `stack!`.
#[allow(clippy::too_many_arguments)]
pub fn dynamic_island_hud<'a, Message: Clone + 'a>(
    id: u64,
    level: HudLevel,
    message: &'a str,
    dismiss_id: Id,
    on_dismiss: Message,
    on_wheel: fn(mouse::ScrollDelta) -> Message,
    on_hold: impl Fn(bool) -> Message + 'a,
    alpha: f32,
    rise: f32,
    glass_ctx: GlassCtx,
) -> Element<'a, Message> {
    let alpha = alpha.clamp(0.0, 1.0);
    let fade = move |c: Color| Color {
        a: c.a * alpha,
        ..c
    };
    let (glyph, tint) = match level {
        HudLevel::Info => (None, palette::TEXT_SECONDARY),
        HudLevel::Warning => (Some(Icon::WifiOff), palette::WARNING),
        HudLevel::Error => (Some(Icon::Close), palette::ERROR_TEXT),
    };

    let close_btn = focusable_button_with_radius(
        dismiss_id,
        button(Element::new(ButtonGlyph {
            glyph: Icon::Close,
            size: 13.0,
            alpha,
        }))
        .padding(8)
        .style(ghost_icon_button_style(false)),
        Some(on_dismiss),
        999.0,
    );

    let mut content = row![].spacing(10).align_y(Alignment::Center);
    if let Some(glyph) = glyph {
        content = content.push(icon(glyph, 15.0, fade(tint)));
    }
    let pill = container(
        content
            .push(
                text(message)
                    .size(13)
                    .font(FONT_MEDIUM)
                    .color(fade(palette::TEXT_PRIMARY)),
            )
            .push(close_btn),
    )
    .padding([8, 14])
    .max_width(680.0);

    // The status pill is a glass capsule: the level colour tints the body instead of a border,
    // and the fade scales body, rim and shadow together.
    let pill = glass_panel(
        mouse_area(pill)
            .on_scroll(on_wheel)
            .on_enter(on_hold(true))
            .on_exit(on_hold(false)),
        glass_ctx,
    )
    .state_key(id)
    .radius(glass::RADIUS_CONTROL)
    .large(false)
    .shadows(glass::SHADOW_CAPSULE)
    .tint(tint, glass::TINT_STATUS_STRENGTH)
    .min_body_alpha(glass::HUD_BODY_ALPHA)
    .backdrop_blur(glass::BLUR_RADIUS)
    .opacity(alpha);

    // The pill floats above the page in the root stack, so the page beneath it loses the cursor.
    // Forward wheel notches over the pill instead of leaving a dead patch over the tiles.
    // Hovering the pill holds its lifetime; leaving resumes it. `rise` lowers the pill during
    // its entrance (the container is bottom-anchored, so less bottom padding means lower).
    container(iced::widget::opaque(pill))
        .width(Length::Fill)
        .padding(iced::Padding {
            top: 12.0,
            right: 16.0,
            bottom: (12.0 - rise).max(0.0),
            left: 16.0,
        })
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
    let btn = focusable_button_with_radius(
        id,
        button(button_glyph(glyph, 16.0))
            .padding([7, 9])
            .style(ghost_icon_button_style(active)),
        on_press,
        8.0,
    );
    tooltip(
        btn,
        container(
            text(tip)
                .size(12)
                .font(FONT_SEMIBOLD)
                .color(palette::TEXT_PRIMARY),
        )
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
    let btn = button(
        row![
            button_glyph(glyph, 14.0),
            text(label).size(12).font(FONT_SEMIBOLD),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([6, 11])
    .style(pill_button_style(active));
    focusable_button_with_radius(id, btn, on_press, 999.0)
}

#[allow(dead_code)]
pub fn regular_font() -> iced::Font {
    FONT_REGULAR
}

#[cfg(test)]
mod traffic_light_tests {
    use super::*;
    use iced::advanced::clipboard::Null as NullClipboard;
    use iced::advanced::renderer::Headless;
    use iced::{Font, Pixels, Point, Theme};

    const HEX: fn(u8, u8, u8) -> Color = Color::from_rgb8;

    fn state() -> TrafficDotState {
        TrafficDotState {
            window_active: true,
            group_hovered: false,
            pressed: false,
            enabled: true,
            alt_held: false,
            maximized: false,
        }
    }

    #[test]
    fn geometry_follows_tahoe_native_values() {
        assert_eq!(TRAFFIC_DOT_SIZE, 14.0);
        assert_eq!(TRAFFIC_DOT_PITCH, 23.0);
        // 9 px visible gap between discs.
        assert_eq!(TRAFFIC_DOT_PITCH - TRAFFIC_DOT_SIZE, 9.0);
        // Native samples: title-only 9, compact toolbar 12, unified toolbar 19.
        assert_eq!(traffic_leading_inset(32.0), 9.0);
        assert_eq!(traffic_leading_inset(40.0), 12.0);
        assert_eq!(traffic_leading_inset(52.0), 19.0);
        // Interpolated and clamped, always whole pixels.
        assert_eq!(traffic_leading_inset(46.0), 16.0);
        assert_eq!(traffic_leading_inset(20.0), 9.0);
        assert_eq!(traffic_leading_inset(80.0), 19.0);
        for bar in 30..60 {
            let inset = traffic_leading_inset(bar as f32);
            assert_eq!(inset, inset.round());
        }
    }

    #[test]
    fn leading_pad_lands_the_first_disc_on_the_native_inset() {
        // Sidebar title bar: 12 px padding + 28 px row + 12 px padding = 52 px bar.
        let sidebar = TrafficPlacement {
            bar_height: 52.0,
            parent_leading: 12.0,
        };
        assert_eq!(traffic_lights_leading_pad(sidebar), 19.0 - 4.5 - 12.0);
        let separate = TrafficPlacement {
            bar_height: 40.0,
            parent_leading: 0.0,
        };
        assert_eq!(traffic_lights_leading_pad(separate), 12.0 - 4.5);
        // The pad never goes negative when a parent already insets further than the native gap.
        let wide_parent = TrafficPlacement {
            bar_height: 40.0,
            parent_leading: 40.0,
        };
        assert_eq!(traffic_lights_leading_pad(wide_parent), 0.0);
    }

    #[test]
    fn active_discs_are_flat_with_opaque_hue_shifted_rims() {
        let close = TrafficKind::Close.active_swatch();
        assert_eq!(close.fill, HEX(0xFF, 0x5F, 0x57));
        assert_eq!(close.rim, HEX(0xE0, 0x46, 0x3E));
        assert_eq!(close.glyph, HEX(0x46, 0x08, 0x04));
        let minimize = TrafficKind::Minimize.active_swatch();
        assert_eq!(minimize.fill, HEX(0xFE, 0xBC, 0x2E));
        assert_eq!(minimize.rim, HEX(0xDE, 0xA1, 0x23));
        assert_eq!(minimize.glyph, HEX(0x90, 0x59, 0x1D));
        let zoom = TrafficKind::Zoom.active_swatch();
        assert_eq!(zoom.fill, HEX(0x28, 0xC8, 0x40));
        assert_eq!(zoom.rim, HEX(0x1A, 0xAB, 0x29));
        assert_eq!(zoom.glyph, HEX(0x2A, 0x62, 0x18));
        for kind in [TrafficKind::Close, TrafficKind::Minimize, TrafficKind::Zoom] {
            let swatch = kind.active_swatch();
            assert_eq!(swatch.rim.a, 1.0, "{kind:?} rim must be opaque");
            assert_eq!(swatch.glyph.a, 1.0, "{kind:?} glyph must be opaque");
            assert_ne!(swatch.rim, swatch.fill);
        }
    }

    #[test]
    fn pressed_discs_darken_to_eighty_percent() {
        for kind in [TrafficKind::Close, TrafficKind::Minimize, TrafficKind::Zoom] {
            let active = kind.active_swatch();
            let pressed = kind.pressed_swatch();
            for (a, p) in [(active.fill, pressed.fill), (active.rim, pressed.rim)] {
                for (a, p) in [(a.r, p.r), (a.g, p.g), (a.b, p.b)] {
                    // 8-bit rounding of `a * 0.80`.
                    assert!(
                        (p * 255.0 - (a * 255.0 * 0.80).round()).abs() < 1.0,
                        "{kind:?}"
                    );
                }
            }
            assert!(
                pressed.glyph.r + pressed.glyph.g + pressed.glyph.b
                    < active.glyph.r + active.glyph.g + active.glyph.b
            );
        }
    }

    #[test]
    fn appearance_follows_appkit_states() {
        // Idle, active window: coloured, no glyph.
        let idle = traffic_appearance(TrafficKind::Close, state());
        assert_eq!(idle.swatch, TrafficKind::Close.active_swatch());
        assert_eq!(idle.glyph, None);

        // Group hover reveals the glyph of every disc without changing the fill.
        let hover = TrafficDotState {
            group_hovered: true,
            ..state()
        };
        for (kind, glyph) in [
            (TrafficKind::Close, Icon::TrafficClose),
            (TrafficKind::Minimize, Icon::TrafficMinimize),
            (TrafficKind::Zoom, Icon::TrafficZoom),
        ] {
            let look = traffic_appearance(kind, hover);
            assert_eq!(look.glyph, Some(glyph));
            assert_eq!(look.swatch, kind.active_swatch());
        }

        // Inactive window: flat grey, no glyph.
        let inactive = TrafficDotState {
            window_active: false,
            ..state()
        };
        for kind in [TrafficKind::Close, TrafficKind::Minimize, TrafficKind::Zoom] {
            let look = traffic_appearance(kind, inactive);
            assert_eq!(look.swatch.fill, HEX(0x4A, 0x4A, 0x4D));
            assert_eq!(look.swatch.rim, HEX(0x58, 0x58, 0x5B));
            assert_eq!(look.glyph, None);
        }

        // Pointer over an inactive window's group colours the discs and shows glyphs again.
        let inactive_hover = TrafficDotState {
            window_active: false,
            group_hovered: true,
            ..state()
        };
        let look = traffic_appearance(TrafficKind::Minimize, inactive_hover);
        assert_eq!(look.swatch, TrafficKind::Minimize.active_swatch());
        assert!(look.glyph.is_some());

        // Pressed: darker swatch and the glyph stays visible.
        let pressed = TrafficDotState {
            pressed: true,
            group_hovered: true,
            ..state()
        };
        let look = traffic_appearance(TrafficKind::Zoom, pressed);
        assert_eq!(look.swatch, TrafficKind::Zoom.pressed_swatch());
        assert_eq!(look.glyph, Some(Icon::TrafficZoom));

        // Disabled: inactive grey, no glyph, no press feedback even while hovered.
        let disabled = TrafficDotState {
            enabled: false,
            group_hovered: true,
            pressed: true,
            ..state()
        };
        let look = traffic_appearance(TrafficKind::Zoom, disabled);
        assert_eq!(look.swatch.fill, palette::TRAFFIC_INACTIVE);
        assert_eq!(look.glyph, None);
    }

    #[test]
    fn zoom_glyph_tracks_maximize_and_option_key() {
        let hover = TrafficDotState {
            group_hovered: true,
            ..state()
        };
        let glyph = |state| traffic_appearance(TrafficKind::Zoom, state).glyph;
        assert_eq!(glyph(hover), Some(Icon::TrafficZoom));
        assert_eq!(
            glyph(TrafficDotState {
                alt_held: true,
                ..hover
            }),
            Some(Icon::TrafficPlus)
        );
        assert_eq!(
            glyph(TrafficDotState {
                maximized: true,
                ..hover
            }),
            Some(Icon::TrafficRestore)
        );
        // Option only changes the zoom disc.
        let alt_close = traffic_appearance(
            TrafficKind::Close,
            TrafficDotState {
                alt_held: true,
                ..hover
            },
        );
        assert_eq!(alt_close.glyph, Some(Icon::TrafficClose));
    }

    #[test]
    fn glyph_svgs_fill_the_disc_box() {
        for glyph in [
            Icon::TrafficClose,
            Icon::TrafficMinimize,
            Icon::TrafficZoom,
            Icon::TrafficRestore,
            Icon::TrafficPlus,
        ] {
            let text = std::str::from_utf8(glyph.svg_bytes()).unwrap();
            assert!(text.contains("viewBox=\"0 0 85.4 85.4\""), "{glyph:?}");
            assert!(text.contains("fill=\"#FFFFFF\""), "{glyph:?}");
        }
    }

    fn renderer() -> iced::Renderer {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(<iced::Renderer as Headless>::new(
                Font::default(),
                Pixels(16.0),
                Some("tiny-skia"),
            ))
            .unwrap()
    }

    fn lights(hovered: bool, active: bool, maximized: bool) -> Element<'static, u8> {
        traffic_lights(
            hovered,
            active,
            maximized,
            TrafficPlacement {
                bar_height: 52.0,
                parent_leading: 0.0,
            },
            |_| 0,
            1,
            2,
            Some(3),
            None,
        )
    }

    fn pixel(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 3] {
        let at = ((y * width + x) * 4) as usize;
        [pixels[at], pixels[at + 1], pixels[at + 2]]
    }

    fn render(element: &mut Element<'static, u8>, size: Size) -> Vec<u8> {
        let mut renderer = renderer();
        let mut tree = Tree::new(&*element);
        let node = element.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        element.as_widget().draw(
            &tree,
            &mut renderer,
            &Theme::Dark,
            &renderer::Style::default(),
            Layout::new(&node),
            mouse::Cursor::Unavailable,
            &Rectangle::with_size(size),
        );
        renderer.screenshot(
            Size::new(size.width as u32, size.height as u32),
            1.0,
            palette::CANVAS,
        )
    }

    #[test]
    fn high_contrast_sidebar_draws_dark_glyph_and_label_on_the_highlight() {
        use iced::advanced::renderer::Renderer as _;
        let mut renderer = renderer();
        let viewport = Rectangle::with_size(Size::new(190.0, 42.0));
        let theme = crate::theme::wallora_high_contrast_theme();
        for (selected, cursor) in [
            (true, mouse::Cursor::Unavailable),
            (false, mouse::Cursor::Available(Point::new(42.0, 16.0))),
        ] {
            let mut el = sidebar_nav_item(
                Id::new("hc-fixture"),
                Icon::Search,
                "Search",
                None,
                selected,
                1_u8,
            );
            let mut tree = Tree::new(&el);
            let node = el.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, viewport.size()),
            );
            let mut msgs = Vec::new();
            let mut shell = Shell::new(&mut msgs);
            el.as_widget_mut().update(
                &mut tree,
                &Event::Window(window::Event::RedrawRequested(iced::time::Instant::now())),
                Layout::new(&node),
                cursor,
                &renderer,
                &mut NullClipboard,
                &mut shell,
                &viewport,
            );
            renderer.reset(viewport);
            el.as_widget().draw(
                &tree,
                &mut renderer,
                &theme,
                &renderer::Style::default(),
                Layout::new(&node),
                cursor,
                &viewport,
            );
            let bytes = renderer.screenshot(Size::new(190, 42), 1.0, Color::BLACK);
            assert_eq!(
                pixel(&bytes, 190, 110, 16),
                [26, 235, 255],
                "expected highlight (selected={selected})"
            );
            for (start, end, name) in [(10, 26, "icon"), (36, 82, "title")] {
                let dark: usize = (start..end)
                    .map(|x| {
                        (9..24)
                            .filter(|y| {
                                let [r, g, b] = pixel(&bytes, 190, x, *y);
                                r < 64 && g < 88 && b < 96
                            })
                            .count()
                    })
                    .sum();
                assert!(
                    dark >= 6,
                    "{name} does not contain the inherited dark ink: {dark} (selected={selected})"
                );
            }
        }
    }

    #[test]
    fn rendered_discs_have_flat_fills_at_native_positions() {
        let size = Size::new(120.0, 28.0);
        let mut el = lights(false, true, false);
        let pixels = render(&mut el, size);
        // First disc left edge = 19 (native unified-toolbar inset), pitch 23, 14 px discs,
        // vertically centred in the 28 px caption target.
        for (slot, fill) in [
            (0, palette::TRAFFIC_CLOSE),
            (1, palette::TRAFFIC_MIN),
            (2, palette::TRAFFIC_MAX),
        ] {
            let cx = 19 + slot * 23 + 7;
            let expected = [
                (fill.r * 255.0).round() as u8,
                (fill.g * 255.0).round() as u8,
                (fill.b * 255.0).round() as u8,
            ];
            assert_eq!(pixel(&pixels, 120, cx, 14), expected, "disc {slot} centre");
            // Flat: a point near the top of the disc has the same fill (no gradient).
            assert_eq!(pixel(&pixels, 120, cx, 9), expected, "disc {slot} flat");
            // Just outside the disc is the window background, not a shadow.
            let canvas = palette::CANVAS;
            let bg = [
                (canvas.r * 255.0).round() as u8,
                (canvas.g * 255.0).round() as u8,
                (canvas.b * 255.0).round() as u8,
            ];
            assert_eq!(pixel(&pixels, 120, cx, 5), bg, "disc {slot} no halo");
            assert_eq!(pixel(&pixels, 120, cx, 23), bg, "disc {slot} no halo");
        }
        // The gap between discs is background.
        let gap = pixel(&pixels, 120, 19 + 14 + 4, 14);
        assert_eq!(gap, pixel(&pixels, 120, 2, 2));
    }

    #[test]
    fn rendered_inactive_discs_are_grey_and_hover_draws_glyphs() {
        let size = Size::new(120.0, 28.0);
        let grey = pixel(&render(&mut lights(false, false, false), size), 120, 26, 14);
        assert_eq!(grey, [0x4A, 0x4A, 0x4D]);

        let plain = render(&mut lights(false, true, false), size);
        let hover = render(&mut lights(true, true, false), size);
        for slot in 0..3u32 {
            let cx = 19 + slot * 23 + 7;
            let changed = (7..21).any(|y| {
                (cx - 4..cx + 4).any(|x| pixel(&plain, 120, x, y) != pixel(&hover, 120, x, y))
            });
            assert!(changed, "disc {slot} must show a glyph on group hover");
        }
        // Minimize glyph is a 1 px bar in the glyph colour on a single pixel row (row 6 of the
        // disc), not smeared over two rows.
        let bar = pixel(&hover, 120, 19 + 23 + 7, 7 + 6);
        assert!(
            bar[0] < 0xA0 && bar[2] < 0x40,
            "minimize glyph pixel {bar:?}"
        );
        let above = pixel(&hover, 120, 19 + 23 + 7, 7 + 4);
        let below = pixel(&hover, 120, 19 + 23 + 7, 7 + 8);
        assert_eq!(above, below);
        assert!(
            above[0] > 0xF0,
            "outside the bar the disc keeps its fill {above:?}"
        );
    }

    #[test]
    fn dot_press_darkens_publishes_on_release_and_keeps_arrow_cursor() {
        let size = Size::new(120.0, 28.0);
        let renderer = renderer();
        let mut el = lights(false, true, false);
        let mut tree = Tree::new(&el);
        let node =
            el.as_widget_mut()
                .layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
        let over_close = mouse::Cursor::Available(Point::new(26.0, 14.0));

        let mut send = |tree: &mut Tree, event: Event, cursor| {
            let mut messages = Vec::new();
            let mut shell = Shell::new(&mut messages);
            el.as_widget_mut().update(
                tree,
                &event,
                Layout::new(&node),
                cursor,
                &renderer,
                &mut NullClipboard,
                &mut shell,
                &Rectangle::with_size(size),
            );
            let captured = shell.is_event_captured();
            (messages, captured)
        };

        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        let (messages, captured) = send(&mut tree, press.clone(), over_close);
        assert!(
            messages.is_empty() && captured,
            "press is captured, not yet a click"
        );
        let (messages, _) = send(&mut tree, release.clone(), over_close);
        assert_eq!(messages, vec![1]);

        // Releasing away from the disc cancels the click.
        let _ = send(&mut tree, press, over_close);
        let away = mouse::Cursor::Available(Point::new(110.0, 14.0));
        let (messages, _) = send(&mut tree, release, away);
        assert!(messages.is_empty());

        // Hit target is the whole 23 px pitch, including the gap beside the disc.
        let in_gap = mouse::Cursor::Available(Point::new(14.5 + 1.0, 3.0));
        let (_, captured) = send(
            &mut tree,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            in_gap,
        );
        assert!(captured);

        assert_eq!(
            el.as_widget().mouse_interaction(
                &tree,
                Layout::new(&node),
                over_close,
                &Rectangle::with_size(size),
                &renderer,
            ),
            mouse::Interaction::default(),
            "traffic lights keep the arrow cursor",
        );
    }

    #[test]
    fn disabled_zoom_is_not_a_click_target() {
        let size = Size::new(120.0, 28.0);
        let renderer = renderer();
        let mut el: Element<'static, u8> = traffic_lights(
            true,
            true,
            false,
            TrafficPlacement {
                bar_height: 52.0,
                parent_leading: 0.0,
            },
            |_| 0,
            1,
            2,
            None,
            None,
        );
        let mut tree = Tree::new(&el);
        let node =
            el.as_widget_mut()
                .layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        let over_zoom = mouse::Cursor::Available(Point::new(19.0 + 46.0 + 7.0, 14.0));
        for event in [
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ] {
            el.as_widget_mut().update(
                &mut tree,
                &event,
                Layout::new(&node),
                over_zoom,
                &renderer,
                &mut NullClipboard,
                &mut shell,
                &Rectangle::with_size(size),
            );
        }
        let captured = shell.is_event_captured();
        // Hover tracking may publish; the disabled disc must never publish a click.
        assert!(!messages.contains(&3));
        assert!(!captured);
    }

    #[test]
    fn focus_ring_is_a_circle_hugging_the_disc() {
        use iced::advanced::widget::operation::{self, Outcome};
        let size = Size::new(120.0, 28.0);
        let mut renderer = renderer();
        let mut el = lights(false, true, false);
        let mut tree = Tree::new(&el);
        let node =
            el.as_widget_mut()
                .layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
        let mut focus = operation::focusable::focus::<()>(Id::new("window-close"));
        el.as_widget_mut()
            .operate(&mut tree, Layout::new(&node), &renderer, &mut focus);
        assert!(matches!(
            operation::Operation::finish(&focus),
            Outcome::None | Outcome::Some(())
        ));
        el.as_widget().draw(
            &tree,
            &mut renderer,
            &Theme::Dark,
            &renderer::Style::default(),
            Layout::new(&node),
            mouse::Cursor::Unavailable,
            &Rectangle::with_size(size),
        );
        let pixels = renderer.screenshot(Size::new(120, 28), 1.0, palette::CANVAS);
        let ring = |x, y| pixel(&pixels, 120, x, y);
        // The ring is anti-aliased on a curve, so match its colour loosely.
        let is_ring = |px: [u8; 3]| px[0] > 0xE0 && px[1] > 0xB8 && px[2] < 0x40;
        // Disc spans x 19..33, y 7..21. Ring: 1 px gap, then 2 px ring on every side.
        assert!(is_ring(ring(19 - 3, 14)), "left of the disc");
        assert!(is_ring(ring(33 + 2, 14)), "right of the disc");
        assert!(is_ring(ring(26, 7 - 3)), "above the disc");
        assert!(is_ring(ring(26, 21 + 2)), "below the disc");
        // Circular, not the 23 x 28 hit-target rectangle: the corner of the target stays clear.
        assert!(!is_ring(ring(14, 1)), "ring must not trace the hit target");
        assert!(
            !is_ring(ring(19 - 3, 7 - 3)),
            "diagonal corner is outside a circle"
        );
        // The neighbouring discs get no ring.
        assert!(!is_ring(ring(42 - 3, 14)));
    }
}
