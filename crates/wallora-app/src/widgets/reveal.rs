//! Spatial transitions built on the `motion` tokens: a surface that grows from the control that
//! opened it ([`Placement`], used by `GlassPanel`) and a page that slides in on a route change
//! ([`Reveal`]). Layout never changes while they run: content is drawn through a transform and
//! the cursor is mapped through its inverse, so input keeps working at every frame.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay};
use iced::time::Instant;
use iced::{
    Color, Element, Event, Length, Point, Rectangle, Size, Transformation, Vector, mouse, window,
};

use super::motion::{self, MEDIUM};
use iced::time::Duration;

/// Where an animated surface sits at progress `p`: scaled about `origin` (the control it grows
/// from) and moved by `offset`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Placement {
    pub origin: Point,
    pub scale: f32,
    pub offset: Vector,
}

impl Placement {
    /// `origin_frac` is the grow point as fractions of `bounds` (`(1.0, 0.0)` is the top-right
    /// corner, where a trailing toolbar button sits). `start_offset` is the displacement at
    /// progress 0; it eases to zero.
    pub(crate) fn new(
        bounds: Rectangle,
        origin_frac: (f32, f32),
        from_scale: f32,
        start_offset: Vector,
        progress: f32,
    ) -> Self {
        let p = progress.clamp(0.0, 1.0);
        Self {
            origin: Point::new(
                bounds.x + bounds.width * origin_frac.0,
                bounds.y + bounds.height * origin_frac.1,
            ),
            scale: from_scale + (1.0 - from_scale) * p,
            offset: Vector::new(start_offset.x * (1.0 - p), start_offset.y * (1.0 - p)),
        }
    }

    pub(crate) fn is_identity(&self) -> bool {
        (self.scale - 1.0).abs() < 1e-4 && self.offset.x.abs() < 1e-3 && self.offset.y.abs() < 1e-3
    }

    #[cfg(test)]
    pub(crate) fn forward(&self, p: Point) -> Point {
        Point::new(
            self.origin.x + (p.x - self.origin.x) * self.scale + self.offset.x,
            self.origin.y + (p.y - self.origin.y) * self.scale + self.offset.y,
        )
    }

    pub(crate) fn inverse(&self, p: Point) -> Point {
        Point::new(
            self.origin.x + (p.x - self.origin.x - self.offset.x) / self.scale,
            self.origin.y + (p.y - self.origin.y - self.offset.y) / self.scale,
        )
    }

    pub(crate) fn transformation(&self) -> Transformation {
        Transformation::translate(self.origin.x + self.offset.x, self.origin.y + self.offset.y)
            * Transformation::scale(self.scale)
            * Transformation::translate(-self.origin.x, -self.origin.y)
    }

    /// The cursor as content laid out untransformed should see it.
    pub(crate) fn cursor(&self, cursor: mouse::Cursor) -> mouse::Cursor {
        match cursor {
            mouse::Cursor::Available(p) => mouse::Cursor::Available(self.inverse(p)),
            other => other,
        }
    }
}

/// Offset a page slides in from when a route opens: forward arrives from the trailing side and
/// back mirrors it. Logical pixels.
pub(crate) const ROUTE_SLIDE: f32 = 16.0;
/// How dim the incoming page starts (widgets have no group opacity, so the fade is a dim that
/// lifts).
const ROUTE_DIM: f32 = 0.35;

struct RevealState {
    key: u64,
    start: Instant,
    progress: f32,
}

/// Slides and fades a page in when its `key` changes (a route change), or grows a floating
/// surface from its trigger when it first mounts ([`Reveal::grow`]). Afterwards it does nothing.
/// A page's first mount never animates, so opening the app is not delayed.
pub(crate) struct Reveal<'a, Message> {
    content: Element<'a, Message>,
    key: u64,
    instant: bool,
    dim: Color,
    origin: (f32, f32),
    from_scale: f32,
    offset: Vector,
    duration: Duration,
    on_mount: bool,
    sidebar: Option<(f32, f32)>,
}

impl<'a, Message> Reveal<'a, Message> {
    /// A page that slides in from the trailing side (`direction` +1) or the leading side (-1)
    /// whenever `key` changes.
    pub(crate) fn route(
        content: impl Into<Element<'a, Message>>,
        key: u64,
        direction: f32,
        instant: bool,
        dim: Color,
    ) -> Self {
        let direction = if direction < 0.0 { -1.0 } else { 1.0 };
        Self {
            content: content.into(),
            key,
            instant,
            dim,
            origin: (0.5, 0.5),
            from_scale: 1.0,
            offset: Vector::new(direction * ROUTE_SLIDE, 0.0),
            duration: MEDIUM,
            on_mount: false,
            sidebar: None,
        }
    }

    /// A popover or sheet that grows from `origin` (fractions of its own bounds, the point nearest
    /// the control that opened it) when it appears.
    pub(crate) fn grow(
        content: impl Into<Element<'a, Message>>,
        origin: (f32, f32),
        from_scale: f32,
        rise: f32,
        duration: Duration,
        instant: bool,
    ) -> Self {
        Self {
            content: content.into(),
            key: 0,
            instant,
            dim: Color::TRANSPARENT,
            origin,
            from_scale,
            offset: Vector::new(0.0, rise),
            duration,
            on_mount: true,
            sidebar: None,
        }
    }

    /// Reserves only the visible width while sliding a full-size sidebar off the left edge.
    /// The labels and controls keep their geometry throughout the transition.
    pub(crate) fn sidebar(
        content: impl Into<Element<'a, Message>>,
        width: f32,
        progress: f32,
    ) -> Self {
        let mut reveal = Self::route(content, 0, 1.0, true, Color::TRANSPARENT);
        reveal.offset = Vector::ZERO;
        reveal.sidebar = Some((width, width * progress));
        reveal
    }

    fn content_layout<'b>(&self, layout: Layout<'b>) -> Layout<'b> {
        if self.sidebar.is_some() {
            layout.children().next().expect("sidebar content")
        } else {
            layout
        }
    }

    fn placement(&self, bounds: Rectangle, progress: f32) -> Placement {
        Placement::new(bounds, self.origin, self.from_scale, self.offset, progress)
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Reveal<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<RevealState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(RevealState {
            key: self.key,
            start: Instant::now(),
            progress: if self.on_mount && !self.instant {
                0.0
            } else {
                1.0
            },
        })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        let state = tree.state.downcast_mut::<RevealState>();
        if state.key != self.key {
            state.key = self.key;
            state.start = Instant::now();
            state.progress = if self.instant { 1.0 } else { 0.0 };
        } else if self.instant {
            state.progress = 1.0;
        }
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.sidebar.map_or_else(
            || self.content.as_widget().size(),
            |(_, visible)| Size::new(Length::Fixed(visible), Length::Fill),
        )
    }

    fn size_hint(&self) -> Size<Length> {
        self.sidebar
            .map_or_else(|| self.content.as_widget().size_hint(), |_| self.size())
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let Some((width, visible)) = self.sidebar else {
            return self
                .content
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, limits);
        };
        let child_limits = layout::Limits::new(
            Size::new(width, limits.min().height),
            Size::new(width, limits.max().height),
        );
        let child =
            self.content
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, &child_limits);
        let height = child.size().height;
        layout::Node::with_children(
            Size::new(visible, height),
            vec![child.move_to(Point::new(visible - width, 0.0))],
        )
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        let layout = self.content_layout(layout);
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<RevealState>();
        if let Event::Window(window::Event::RedrawRequested(now)) = event
            && state.progress < 1.0
        {
            let t = now.saturating_duration_since(state.start).as_secs_f32()
                / self.duration.as_secs_f32().max(f32::EPSILON);
            state.progress = state.progress.max(motion::ease_out(t));
            if state.progress < 1.0 {
                shell.request_redraw();
            }
        }
        let placement = self.placement(layout.bounds(), state.progress);
        let layout = self.content_layout(layout);
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            placement.cursor(cursor),
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let progress = tree.state.downcast_ref::<RevealState>().progress;
        let bounds = layout.bounds();
        if self.sidebar.is_some() {
            // Iced clips in window coordinates, including the part that moved off-screen.
            if let Some(clip) = bounds.intersection(viewport) {
                renderer.with_layer(clip, |renderer| {
                    self.content.as_widget().draw(
                        &tree.children[0],
                        renderer,
                        theme,
                        style,
                        self.content_layout(layout),
                        cursor,
                        &clip,
                    );
                });
            }
            return;
        }
        let placement = self.placement(bounds, progress);
        if placement.is_identity() {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                layout,
                cursor,
                viewport,
            );
            return;
        }
        let content = &self.content;
        let child = &tree.children[0];
        let clip = bounds.intersection(viewport);
        // The slide must not paint outside the page area, so it runs in a clipped layer.
        renderer.with_layer(clip.unwrap_or(bounds), |renderer| {
            renderer.with_transformation(placement.transformation(), |renderer| {
                content.as_widget().draw(
                    child,
                    renderer,
                    theme,
                    style,
                    layout,
                    placement.cursor(cursor),
                    viewport,
                );
            });
        });
        if let Some(clip) = clip {
            let dim = Color {
                a: self.dim.a * ROUTE_DIM * (1.0 - progress),
                ..self.dim
            };
            // A later layer, so the dim lands above everything the page drew.
            renderer.with_layer(clip, |renderer| {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: clip,
                        ..Default::default()
                    },
                    dim,
                );
            });
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let progress = tree.state.downcast_ref::<RevealState>().progress;
        let placement = self.placement(layout.bounds(), progress);
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            self.content_layout(layout),
            placement.cursor(cursor),
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        let progress = tree.state.downcast_ref::<RevealState>().progress;
        let placement = self.placement(layout.bounds(), progress);
        if (placement.scale - 1.0).abs() >= 1e-4 {
            return None;
        }
        let layout = self.content_layout(layout);
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation + placement.offset,
        )
    }
}

impl<'a, Message: 'a> From<Reveal<'a, Message>> for Element<'a, Message> {
    fn from(enter: Reveal<'a, Message>) -> Self {
        Element::new(enter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::clipboard::Null;
    use iced::advanced::renderer::Headless;
    use iced::time::Duration;
    use iced::widget::{Space, button, tooltip};

    #[test]
    fn placement_grows_from_the_origin_and_input_maps_back() {
        let bounds = Rectangle::new(Point::new(100.0, 50.0), Size::new(200.0, 100.0));
        let start = Placement::new(bounds, (1.0, 0.0), 0.9, Vector::new(0.0, 8.0), 0.0);
        // The top-right corner is the fixed point of the scale; only the offset moves it.
        assert_eq!(
            start.forward(Point::new(300.0, 50.0)),
            Point::new(300.0, 58.0)
        );
        let end = Placement::new(bounds, (1.0, 0.0), 0.9, Vector::new(0.0, 8.0), 1.0);
        assert!(end.is_identity());
        assert!(!start.is_identity());
        for p in [Point::new(120.0, 70.0), Point::new(299.0, 149.0)] {
            let there = start.forward(p);
            let back = start.inverse(there);
            assert!((back.x - p.x).abs() < 1e-3 && (back.y - p.y).abs() < 1e-3);
        }
        // Mid-flight the surface is between the two states.
        let mid = Placement::new(bounds, (1.0, 0.0), 0.9, Vector::new(0.0, 8.0), 0.5);
        assert!(mid.scale > 0.9 && mid.scale < 1.0);
        assert!(mid.offset.y > 0.0 && mid.offset.y < 8.0);
    }

    fn renderer() -> iced::Renderer {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(<iced::Renderer as Headless>::new(
                iced::Font::default(),
                iced::Pixels(16.0),
                Some("tiny-skia"),
            ))
            .unwrap()
    }

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Pressed,
    }

    struct Ui {
        element: Element<'static, Msg>,
        tree: Tree,
        node: layout::Node,
        renderer: iced::Renderer,
    }

    impl Ui {
        fn new(key: u64, instant: bool) -> Self {
            let renderer = renderer();
            let mut element: Element<'static, Msg> = Reveal::route(
                button(Space::new().width(100).height(40)).on_press(Msg::Pressed),
                key,
                1.0,
                instant,
                Color::BLACK,
            )
            .into();
            let mut tree = Tree::new(&element);
            let node = element.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, Size::new(200.0, 100.0)),
            );
            Self {
                element,
                tree,
                node,
                renderer,
            }
        }

        fn rebuild(&mut self, key: u64, instant: bool) {
            let mut next: Element<'static, Msg> = Reveal::route(
                button(Space::new().width(100).height(40)).on_press(Msg::Pressed),
                key,
                1.0,
                instant,
                Color::BLACK,
            )
            .into();
            self.tree.diff(&next);
            self.node = next.as_widget_mut().layout(
                &mut self.tree,
                &self.renderer,
                &layout::Limits::new(Size::ZERO, Size::new(200.0, 100.0)),
            );
            self.element = next;
        }

        fn frame(&mut self, now: Instant) -> window::RedrawRequest {
            let mut messages = Vec::new();
            let mut shell = Shell::new(&mut messages);
            self.element.as_widget_mut().update(
                &mut self.tree,
                &Event::Window(window::Event::RedrawRequested(now)),
                Layout::new(&self.node),
                mouse::Cursor::Unavailable,
                &self.renderer,
                &mut Null,
                &mut shell,
                &Rectangle::with_size(Size::new(200.0, 100.0)),
            );
            shell.redraw_request()
        }

        fn click(&mut self, at: Point) -> Vec<Msg> {
            let mut messages = Vec::new();
            for event in [
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ] {
                let mut shell = Shell::new(&mut messages);
                self.element.as_widget_mut().update(
                    &mut self.tree,
                    &event,
                    Layout::new(&self.node),
                    mouse::Cursor::Available(at),
                    &self.renderer,
                    &mut Null,
                    &mut shell,
                    &Rectangle::with_size(Size::new(200.0, 100.0)),
                );
            }
            messages
        }
    }

    #[test]
    fn a_route_change_slides_in_once_then_goes_idle_and_first_mount_is_static() {
        use window::RedrawRequest::{NextFrame, Wait};
        let mut ui = Ui::new(1, false);
        let t0 = Instant::now();
        assert_eq!(ui.frame(t0), Wait, "first mount never animates");
        ui.rebuild(1, false);
        assert_eq!(ui.frame(t0), Wait, "same route, no motion");
        ui.rebuild(2, false);
        assert_eq!(ui.frame(t0 + Duration::from_millis(40)), NextFrame);
        assert_eq!(ui.frame(t0 + MEDIUM * 4), Wait);
        assert_eq!(ui.frame(t0 + MEDIUM * 5), Wait, "idle again: no frames");
    }

    #[test]
    fn a_popover_grows_when_it_mounts_and_lands_at_once_under_reduce_motion() {
        use window::RedrawRequest::{NextFrame, Wait};
        for (instant, first, later) in [(false, NextFrame, Wait), (true, Wait, Wait)] {
            let renderer = renderer();
            let mut element: Element<'static, Msg> = Reveal::grow(
                button(Space::new().width(100).height(40)).on_press(Msg::Pressed),
                (1.0, 0.0),
                0.94,
                -6.0,
                motion::SHORT,
                instant,
            )
            .into();
            let mut tree = Tree::new(&element);
            let node = element.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, Size::new(200.0, 100.0)),
            );
            let mut frame = |at: Instant| {
                let mut messages = Vec::new();
                let mut shell = Shell::new(&mut messages);
                element.as_widget_mut().update(
                    &mut tree,
                    &Event::Window(window::Event::RedrawRequested(at)),
                    Layout::new(&node),
                    mouse::Cursor::Unavailable,
                    &renderer,
                    &mut Null,
                    &mut shell,
                    &Rectangle::with_size(Size::new(200.0, 100.0)),
                );
                shell.redraw_request()
            };
            let t0 = Instant::now();
            assert_eq!(frame(t0 + Duration::from_millis(10)), first);
            assert_eq!(
                frame(t0 + motion::SHORT * 4),
                later,
                "settled: no more frames"
            );
        }
    }

    #[test]
    fn reduce_motion_skips_the_slide_and_input_works_mid_flight() {
        use window::RedrawRequest::Wait;
        let mut ui = Ui::new(1, true);
        ui.rebuild(2, true);
        assert_eq!(ui.frame(Instant::now()), Wait);
        assert_eq!(ui.click(Point::new(50.0, 20.0)), vec![Msg::Pressed]);

        // Mid-slide the content is shifted 16 px right: the button is clickable where it is
        // drawn and not where it would have been at rest.
        let mut moving = Ui::new(1, false);
        moving.rebuild(2, false);
        let drawn_at = Point::new(100.0 + ROUTE_SLIDE - 2.0, 20.0);
        assert_eq!(moving.click(drawn_at), vec![Msg::Pressed]);
        assert!(moving.click(Point::new(5.0, 20.0)).is_empty());
    }

    #[test]
    fn reveal_forwards_child_tooltip_overlay_once_unscaled() {
        let renderer = renderer();
        let viewport = Rectangle::with_size(Size::new(200.0, 100.0));
        let make_route = |key| -> Element<'static, Msg> {
            Reveal::route(
                tooltip(
                    button(Space::new().width(100).height(40)).on_press(Msg::Pressed),
                    "Refresh",
                    tooltip::Position::Bottom,
                ),
                key,
                1.0,
                false,
                Color::BLACK,
            )
            .into()
        };

        let mut route_el = make_route(1);
        let mut route_tree = Tree::new(&route_el);
        let next = make_route(2);
        route_tree.diff(&next);
        route_el = next;
        let route_node = route_el.as_widget_mut().layout(
            &mut route_tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, viewport.size()),
        );
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        route_el.as_widget_mut().update(
            &mut route_tree,
            &Event::Mouse(mouse::Event::CursorMoved {
                position: Point::new(20.0 + ROUTE_SLIDE, 20.0),
            }),
            Layout::new(&route_node),
            mouse::Cursor::Available(Point::new(20.0 + ROUTE_SLIDE, 20.0)),
            &renderer,
            &mut Null,
            &mut shell,
            &viewport,
        );
        assert!(
            route_el
                .as_widget_mut()
                .overlay(
                    &mut route_tree,
                    Layout::new(&route_node),
                    &renderer,
                    &viewport,
                    Vector::ZERO,
                )
                .is_some(),
            "Reveal::route must forward child overlays such as tooltips"
        );

        let mut grow_el: Element<'static, Msg> = Reveal::grow(
            tooltip(
                button(Space::new().width(100).height(40)).on_press(Msg::Pressed),
                "Tile size",
                tooltip::Position::Bottom,
            ),
            (1.0, 0.0),
            0.94,
            -6.0,
            motion::SHORT,
            false,
        )
        .into();
        let mut grow_tree = Tree::new(&grow_el);
        let grow_node = grow_el.as_widget_mut().layout(
            &mut grow_tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, viewport.size()),
        );
        let mut shell = Shell::new(&mut messages);
        let grow_cursor = mouse::Cursor::Available(Point::new(50.0, 20.0));
        grow_el.as_widget_mut().update(
            &mut grow_tree,
            &Event::Mouse(mouse::Event::CursorMoved {
                position: Point::new(50.0, 20.0),
            }),
            Layout::new(&grow_node),
            grow_cursor,
            &renderer,
            &mut Null,
            &mut shell,
            &viewport,
        );
        assert!(
            grow_el
                .as_widget_mut()
                .overlay(
                    &mut grow_tree,
                    Layout::new(&grow_node),
                    &renderer,
                    &viewport,
                    Vector::ZERO,
                )
                .is_none(),
            "scaled mid-grow overlay must stay suppressed until scale == 1.0"
        );

        let settled_at = Instant::now() + motion::SHORT * 4;
        let mut shell = Shell::new(&mut messages);
        grow_el.as_widget_mut().update(
            &mut grow_tree,
            &Event::Window(window::Event::RedrawRequested(settled_at)),
            Layout::new(&grow_node),
            grow_cursor,
            &renderer,
            &mut Null,
            &mut shell,
            &viewport,
        );
        assert!(
            grow_el
                .as_widget_mut()
                .overlay(
                    &mut grow_tree,
                    Layout::new(&grow_node),
                    &renderer,
                    &viewport,
                    Vector::ZERO,
                )
                .is_some(),
            "settled Reveal::grow must forward child overlays"
        );
    }
}
