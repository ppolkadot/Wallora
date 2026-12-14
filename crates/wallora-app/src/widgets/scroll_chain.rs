//! Lets a nested scrollable hand the wheel to the page once it reaches its limit.
//!
//! Iced's scrollable keeps capturing wheel notches for 1.5 s after its last movement (its
//! "transaction"), even when it is already at the limit and cannot move any further. A short list
//! inside a page therefore traps the wheel: the user reaches the end of the list, keeps spinning,
//! and the page stays dead until the pause. [`ScrollChain`] checks the inner scrollable's real
//! position before each notch and withholds a notch that would only push against a limit, so the
//! enclosing page scroller receives it immediately.
//!
//! The wrapped scrollable must scroll vertically (every current caller does). The notch is
//! converted exactly like Iced's own scrollable does it: a line notch moves 60 px, a pixel delta
//! moves as reported, and holding Shift turns a line notch's vertical movement into horizontal
//! movement (which a vertical scrollable ignores, so that notch is never withheld from or
//! captured for it). The cursor must also be over the scrollable itself.
//!
//! With [`ScrollChain::glide`] the chain also scrolls smoothly: line notches (a mouse wheel) and
//! keyboard requests ([`ScrollRequest`]) ease to a retargetable offset instead of jumping, while
//! pixel deltas from precision touchpads pass straight through to the scrollable. The glide
//! moves the scrollable from its own `RedrawRequested` handling and then forwards that event, so
//! the scrollable's `on_scroll` (and the gallery's virtualization) sees every intermediate
//! offset. Frames are requested only while the glide runs; Reduce Motion turns it off.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::operation::{Operation, Scrollable};
use iced::advanced::widget::{Id, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, mouse, overlay};
use iced::keyboard;
use iced::time::{Duration, Instant};
use iced::widget::operation::AbsoluteOffset;
use iced::{Element, Event, Length, Rectangle, Size, Vector, window};

use crate::widgets::motion::{self, Curve, Transition};

/// Pixels Iced moves per wheel line; mirrors `iced_widget::scrollable`.
const LINE_PIXELS: f32 = 60.0;
/// Offsets within this distance of a limit count as "at the limit".
const EDGE_EPSILON: f32 = 0.5;

/// A keyboard (or programmatic) scroll request for a [`ScrollChain`] with an [`Id`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScrollRequest {
    /// Scroll to an absolute offset in content pixels.
    To(f32),
    /// Scroll by a number of viewport heights (`1.0` is a full page).
    Pages(f32),
    /// Scroll by content pixels (positive is down).
    By(f32),
    Top,
    Bottom,
}

pub struct ScrollChain<'a, Message, Theme = iced::Theme, Renderer = iced::Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    id: Option<Id>,
    glide: bool,
}

impl<'a, Message, Theme, Renderer> ScrollChain<'a, Message, Theme, Renderer> {
    pub fn new(content: impl Into<Element<'a, Message, Theme, Renderer>>) -> Self {
        Self {
            content: content.into(),
            id: None,
            glide: false,
        }
    }

    /// Names the chain so [`scroll_request`] can reach it.
    pub fn id(mut self, id: Id) -> Self {
        self.id = Some(id);
        self
    }

    /// Eases wheel notches and keyboard requests. Off (instant) under Reduce Motion.
    pub fn glide(mut self, on: bool) -> Self {
        self.glide = on;
        self
    }
}

/// A nested or sheet scroller: eased wheel notches, instant under Reduce Motion.
pub fn smooth<'a, Message, Theme, Renderer>(
    content: impl Into<Element<'a, Message, Theme, Renderer>>,
) -> ScrollChain<'a, Message, Theme, Renderer> {
    ScrollChain::new(content).glide(!motion::reduced())
}

/// A page scroller: eased wheel and keyboard scrolling named `id`, instant under Reduce Motion.
pub fn page_scroller<'a, Message, Theme, Renderer>(
    id: Id,
    content: impl Into<Element<'a, Message, Theme, Renderer>>,
) -> ScrollChain<'a, Message, Theme, Renderer> {
    ScrollChain::new(content).id(id).glide(!motion::reduced())
}

/// An operation that hands a [`ScrollRequest`] to the [`ScrollChain`] named `target`.
pub fn scroll_request(target: Id, request: ScrollRequest) -> impl Operation<()> {
    struct Deliver {
        target: Id,
        request: ScrollRequest,
    }
    impl Operation<()> for Deliver {
        fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation<()>)) {
            visit(self);
        }

        fn custom(&mut self, id: Option<&Id>, _bounds: Rectangle, state: &mut dyn std::any::Any) {
            if id == Some(&self.target)
                && let Some(state) = state.downcast_mut::<ChainState>()
            {
                state.pending.push(self.request);
            }
        }
    }
    Deliver { target, request }
}

/// Moves the first scrollable inside the wrapped content to an absolute offset.
struct ScrollTo(Option<f32>);

impl Operation<()> for ScrollTo {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation<()>)) {
        if self.0.is_some() {
            visit(self);
        }
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        _bounds: Rectangle,
        _content_bounds: Rectangle,
        _translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        if let Some(y) = self.0.take() {
            state.scroll_to(AbsoluteOffset {
                x: None,
                y: Some(y),
            });
        }
    }
}

/// Duration of one wheel notch's glide (the 120-180 ms band).
const WHEEL_GLIDE: Duration = motion::SHORT;
/// Page, Home and End moves travel further and take longer.
const JUMP_GLIDE: Duration = motion::MEDIUM;
/// The scrollable moved by something else (scrollbar drag, programmatic jump) by more than this.
const EXTERNAL_MOVE: f32 = 1.5;

/// Captures the geometry of the first scrollable inside the wrapped content.
#[derive(Default)]
struct ProbeScrollable {
    found: Option<(Rectangle, Rectangle, Vector)>,
    cursor: Option<iced::Point>,
    over_nested: bool,
}

impl Operation<()> for ProbeScrollable {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation<()>)) {
        if self.found.is_none() || (self.cursor.is_some() && !self.over_nested) {
            visit(self);
        }
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        if self.found.is_none() {
            self.found = Some((bounds, content_bounds, translation));
            self.cursor = self
                .cursor
                .filter(|point| bounds.contains(*point))
                .map(|point| point + translation);
        } else if self.cursor.is_some_and(|point| bounds.contains(point)) {
            self.over_nested = true;
        }
    }
}

/// Vertical movement (content pixels, positive = down) that `delta` asks of a vertical
/// scrollable. Mirrors `iced_widget::scrollable`'s wheel conversion: Shift swaps a line notch's
/// axes (so its vertical part comes from the horizontal wheel), pixel deltas ignore Shift.
fn wheel_offset_dy(delta: mouse::ScrollDelta, shift: bool) -> f32 {
    match delta {
        mouse::ScrollDelta::Lines { x, y } => {
            // Iced's own macOS pre-swap and the Shift swap cancel there.
            let (x, y) = if cfg!(target_os = "macos") && shift {
                (y, x)
            } else {
                (x, y)
            };
            let vertical = if shift { x } else { y };
            -vertical * LINE_PIXELS
        }
        mouse::ScrollDelta::Pixels { y, .. } => -y,
    }
}

/// Whether a wheel notch moving the content by `offset_dy` pixels would be a no-op because the
/// scrollable already sits at that limit (or has nothing to scroll, or the notch has no vertical
/// part at all).
fn pushes_against_limit(
    offset_dy: f32,
    bounds: Rectangle,
    content: Rectangle,
    offset: f32,
) -> bool {
    let max = (content.height - bounds.height).max(0.0);
    max <= EDGE_EPSILON
        || offset_dy.abs() <= f32::EPSILON
        || (offset_dy < 0.0 && offset <= EDGE_EPSILON)
        || (offset_dy > 0.0 && offset >= max - EDGE_EPSILON)
}

/// Keyboard modifiers as the wrapped scrollable last saw them, plus the running glide.
struct ChainState {
    shift: bool,
    glide: Transition,
    /// The offset this chain last wrote; a different reading means someone else moved it.
    applied: Option<f32>,
    pending: Vec<ScrollRequest>,
}

impl Default for ChainState {
    fn default() -> Self {
        Self {
            shift: false,
            glide: Transition::at(0.0, Instant::now()),
            applied: None,
            pending: Vec::new(),
        }
    }
}

impl ChainState {
    /// Where the content is heading: the glide target while it runs, else the live offset.
    fn base(&self, live: f32) -> f32 {
        if self.applied.is_some() {
            self.glide.target()
        } else {
            live
        }
    }

    fn stop(&mut self) {
        self.applied = None;
    }
}

fn probe<Message, Theme, Renderer>(
    content: &mut Element<'_, Message, Theme, Renderer>,
    tree: &mut Tree,
    layout: Layout<'_>,
    renderer: &Renderer,
    cursor: Option<iced::Point>,
) -> ProbeScrollable
where
    Renderer: iced::advanced::Renderer,
{
    let mut found = ProbeScrollable {
        cursor,
        ..ProbeScrollable::default()
    };
    content
        .as_widget_mut()
        .operate(&mut tree.children[0], layout, renderer, &mut found);
    found
}

impl<Message, Theme, Renderer> ScrollChain<'_, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    /// Applies a pending keyboard request and writes the glide's current offset to the
    /// scrollable. Called before the frame event reaches the scrollable, so its `on_scroll`
    /// reports the new offset in the same frame.
    fn advance_glide(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        now: Instant,
    ) {
        let state = tree.state.downcast_mut::<ChainState>();
        if state.pending.is_empty() && state.applied.is_none() {
            return;
        }
        let Some((bounds, content, translation)) =
            probe(&mut self.content, tree, layout, renderer, None).found
        else {
            let state = tree.state.downcast_mut::<ChainState>();
            state.pending.clear();
            state.stop();
            return;
        };
        let max = (content.height - bounds.height).max(0.0);
        let state = tree.state.downcast_mut::<ChainState>();
        // Someone else (scrollbar drag, a jump) moved the content: stop gliding.
        if state
            .applied
            .is_some_and(|applied| (applied - translation.y).abs() > EXTERNAL_MOVE)
        {
            state.stop();
        }
        let base = state.base(translation.y).clamp(0.0, max);
        let has_requests = !state.pending.is_empty();
        let target = state.pending.drain(..).fold(base, |offset, request| {
            match request {
                ScrollRequest::To(y) => y,
                ScrollRequest::Pages(pages) => offset + pages * bounds.height * 0.9,
                ScrollRequest::By(dy) => offset + dy,
                ScrollRequest::Top => 0.0,
                ScrollRequest::Bottom => max,
            }
            .clamp(0.0, max)
        });
        if has_requests && self.glide {
            if state.applied.is_none() {
                state.glide.jump(translation.y, now);
            }
            state.glide.retarget(target, now, JUMP_GLIDE, Curve::InOut);
            state.applied = Some(translation.y);
        }
        if !has_requests && state.applied.is_none() {
            return;
        }
        let y = if self.glide {
            state.glide.value(now)
        } else {
            target
        };
        let active = self.glide && state.glide.is_active(now);
        state.applied = if active { Some(y) } else { None };
        let mut op = ScrollTo(Some(y));
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, &mut op);
        if active {
            shell.request_redraw();
        }
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for ScrollChain<'_, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<ChainState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(ChainState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(id) = &self.id {
            operation.custom(
                Some(id),
                layout.bounds(),
                tree.state.downcast_mut::<ChainState>(),
            );
        }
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
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if let Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) = event {
            tree.state.downcast_mut::<ChainState>().shift = modifiers.shift();
        }
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            self.advance_glide(tree, layout, renderer, shell, *now);
        }
        if let Event::Mouse(mouse::Event::WheelScrolled { delta }) = event {
            let shift = tree.state.downcast_ref::<ChainState>().shift;
            let probe = probe(
                &mut self.content,
                tree,
                layout,
                renderer,
                cursor.position_over(*viewport),
            );
            if probe.over_nested {
                // Let Iced dispatch to the pane under the cursor first (e.g. an actual-pixel
                // preview inside the compact Detail scroller).
                tree.state.downcast_mut::<ChainState>().stop();
            } else if !shell.is_event_captured()
                && let Some((bounds, content, translation)) = probe.found
                && cursor.is_over(bounds)
            {
                let now = Instant::now();
                let dy = wheel_offset_dy(*delta, shift);
                let base = tree.state.downcast_ref::<ChainState>().base(translation.y);
                if pushes_against_limit(dy, bounds, content, base) {
                    // Not forwarded: the inner scrollable neither captures nor extends its
                    // transaction, so the page behind it receives the notch.
                    return;
                }
                let state = tree.state.downcast_mut::<ChainState>();
                if self.glide && matches!(delta, mouse::ScrollDelta::Lines { .. }) {
                    // A mouse-wheel notch eases to a retargeted offset; repeated notches
                    // continue from the visible position toward the summed target.
                    let max = (content.height - bounds.height).max(0.0);
                    let to = (base + dy).clamp(0.0, max);
                    if state.applied.is_none() {
                        state.glide.jump(translation.y, now);
                    }
                    state.glide.retarget(to, now, WHEEL_GLIDE, Curve::Out);
                    state.applied = Some(translation.y);
                    shell.capture_event();
                    shell.request_redraw();
                    return;
                }
                // Touchpad pixel deltas are already smooth: they go straight through.
                state.stop();
            }
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message, Theme, Renderer> From<ScrollChain<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(chain: ScrollChain<'a, Message, Theme, Renderer>) -> Self {
        Self::new(chain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::layout::{self, Layout};
    use iced::advanced::renderer::Headless;
    use iced::widget::{Space, column, scrollable};
    use iced::window;
    use iced::{Font, Pixels, Point};

    fn lines(x: f32, y: f32) -> mouse::ScrollDelta {
        mouse::ScrollDelta::Lines { x, y }
    }

    #[test]
    fn wheel_conversion_matches_icheds_scrollable() {
        // One notch down is 60 px of content movement.
        assert_eq!(wheel_offset_dy(lines(0.0, -1.0), false), 60.0);
        assert_eq!(wheel_offset_dy(lines(0.0, 2.0), false), -120.0);
        // Pixel deltas pass through and ignore Shift.
        let pixels = mouse::ScrollDelta::Pixels { x: 0.0, y: -30.0 };
        assert_eq!(wheel_offset_dy(pixels, false), 30.0);
        assert_eq!(wheel_offset_dy(pixels, true), 30.0);
        if !cfg!(target_os = "macos") {
            // Shift turns the vertical wheel into horizontal movement: nothing vertical is left.
            assert_eq!(wheel_offset_dy(lines(0.0, -1.0), true), 0.0);
            // ... and the horizontal wheel into vertical movement.
            assert_eq!(wheel_offset_dy(lines(-1.0, 0.0), true), 60.0);
            // Without Shift a horizontal-only notch has no vertical part.
            assert_eq!(wheel_offset_dy(lines(-1.0, 0.0), false), 0.0);
        }
    }

    #[test]
    fn limits_withhold_only_notches_that_cannot_move() {
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(100.0, 100.0));
        let content = Rectangle::new(Point::ORIGIN, Size::new(100.0, 300.0));
        // Top: up is withheld, down moves.
        assert!(pushes_against_limit(-60.0, bounds, content, 0.0));
        assert!(!pushes_against_limit(60.0, bounds, content, 0.0));
        // Middle: both directions move.
        assert!(!pushes_against_limit(-60.0, bounds, content, 100.0));
        assert!(!pushes_against_limit(60.0, bounds, content, 100.0));
        // Bottom (max offset is 200): down is withheld, up moves.
        assert!(pushes_against_limit(60.0, bounds, content, 200.0));
        assert!(!pushes_against_limit(-60.0, bounds, content, 200.0));
        // A notch with no vertical part never counts as scrolling.
        assert!(pushes_against_limit(0.0, bounds, content, 100.0));
        // Short content has nothing to scroll at all.
        let short = Rectangle::new(Point::ORIGIN, Size::new(100.0, 80.0));
        assert!(pushes_against_limit(60.0, bounds, short, 0.0));
    }

    /// A 100 px viewport over 300 px of content, wrapped in a chain, driven with real events.
    struct Harness {
        element: Element<'static, ()>,
        tree: Tree,
        renderer: iced::Renderer,
        node: layout::Node,
    }

    impl Harness {
        fn new() -> Self {
            Self::with(false)
        }

        fn element(glide: bool) -> Element<'static, ()> {
            ScrollChain::new(
                scrollable(column![Space::new().height(300.0)].width(Length::Fill))
                    .height(Length::Fixed(100.0)),
            )
            .id(Id::new("page"))
            .glide(glide)
            .into()
        }

        fn with(glide: bool) -> Self {
            Self::from_element(Self::element(glide))
        }

        fn from_element(mut element: Element<'static, ()>) -> Self {
            let renderer = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio runtime")
                .block_on(<iced::Renderer as Headless>::new(
                    Font::default(),
                    Pixels(16.0),
                    Some("tiny-skia"),
                ))
                .expect("tiny-skia");
            let mut tree = Tree::new(&element);
            let node = element.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, Size::new(200.0, 400.0)),
            );
            Self {
                element,
                tree,
                renderer,
                node,
            }
        }

        /// Sends `event` and reports whether the chain (and so the page behind it) saw it
        /// captured.
        fn send(&mut self, event: Event, cursor: Option<Point>) -> bool {
            let mut messages = Vec::new();
            let mut shell = Shell::new(&mut messages);
            let mut clipboard = iced::advanced::clipboard::Null;
            let cursor = cursor.map_or(mouse::Cursor::Unavailable, mouse::Cursor::Available);
            self.element.as_widget_mut().update(
                &mut self.tree,
                &event,
                Layout::new(&self.node),
                cursor,
                &self.renderer,
                &mut clipboard,
                &mut shell,
                &Rectangle::with_size(Size::new(200.0, 400.0)),
            );
            shell.is_event_captured()
        }

        /// Delivers a frame at `now` and reports the redraw the chain asked for.
        fn frame(&mut self, now: Instant) -> window::RedrawRequest {
            let mut messages = Vec::new();
            let mut shell = Shell::new(&mut messages);
            let mut clipboard = iced::advanced::clipboard::Null;
            self.element.as_widget_mut().update(
                &mut self.tree,
                &Event::Window(window::Event::RedrawRequested(now)),
                Layout::new(&self.node),
                mouse::Cursor::Unavailable,
                &self.renderer,
                &mut clipboard,
                &mut shell,
                &Rectangle::with_size(Size::new(200.0, 400.0)),
            );
            shell.redraw_request()
        }

        fn request(&mut self, request: ScrollRequest) {
            let mut op = scroll_request(Id::new("page"), request);
            self.element.as_widget_mut().operate(
                &mut self.tree,
                Layout::new(&self.node),
                &self.renderer,
                &mut op,
            );
        }

        fn jump_to(&mut self, y: f32) {
            let mut op = ScrollTo(Some(y));
            self.element.as_widget_mut().operate(
                &mut self.tree,
                Layout::new(&self.node),
                &self.renderer,
                &mut op,
            );
        }

        fn offset(&mut self) -> f32 {
            struct Offset(f32);
            impl Operation<()> for Offset {
                fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation<()>)) {
                    visit(self);
                }
                fn scrollable(
                    &mut self,
                    _id: Option<&Id>,
                    _bounds: Rectangle,
                    _content: Rectangle,
                    translation: Vector,
                    _state: &mut dyn Scrollable,
                ) {
                    self.0 = translation.y;
                }
            }
            let mut probe = Offset(0.0);
            self.element.as_widget_mut().operate(
                &mut self.tree,
                Layout::new(&self.node),
                &self.renderer,
                &mut probe,
            );
            probe.0
        }
    }

    #[test]
    fn nested_preview_consumes_the_wheel_and_page_glides_do_not_pan_it() {
        let page = ScrollChain::new(
            scrollable(column![
                Space::new().width(Length::Fill).height(40),
                scrollable(Space::new().width(Length::Fill).height(300)).height(60),
                Space::new().width(Length::Fill).height(300),
            ])
            .height(100),
        )
        .id(Id::new("page"))
        .glide(true);
        let mut ui = Harness::from_element(page.into());

        #[derive(Default)]
        struct Offsets(Vec<f32>);
        impl Operation<()> for Offsets {
            fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation<()>)) {
                visit(self);
            }
            fn scrollable(
                &mut self,
                _id: Option<&Id>,
                _bounds: Rectangle,
                _content: Rectangle,
                translation: Vector,
                _state: &mut dyn Scrollable,
            ) {
                self.0.push(translation.y);
            }
        }
        let offsets = |ui: &mut Harness| {
            let mut offsets = Offsets::default();
            ui.element.as_widget_mut().operate(
                &mut ui.tree,
                Layout::new(&ui.node),
                &ui.renderer,
                &mut offsets,
            );
            offsets.0
        };
        assert!(ui.send(
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: lines(0.0, -1.0)
            }),
            Some(Point::new(15.0, 65.0)),
        ));
        let now = Instant::now();
        ui.frame(now + WHEEL_GLIDE * 2);
        assert_eq!(offsets(&mut ui), [0.0, 60.0]);

        ui.request(ScrollRequest::By(20.0));
        ui.frame(now + WHEEL_GLIDE * 3);
        ui.frame(now + WHEEL_GLIDE * 3 + JUMP_GLIDE * 2);
        assert_eq!(offsets(&mut ui), [20.0, 60.0]);
    }

    fn wheel(delta: mouse::ScrollDelta) -> Event {
        Event::Mouse(mouse::Event::WheelScrolled { delta })
    }

    fn shift(on: bool) -> Event {
        Event::Keyboard(keyboard::Event::ModifiersChanged(if on {
            keyboard::Modifiers::SHIFT
        } else {
            keyboard::Modifiers::empty()
        }))
    }

    const INSIDE: Point = Point::new(50.0, 50.0);
    const OUTSIDE: Point = Point::new(150.0, 250.0);

    #[test]
    fn the_wheel_chains_to_the_page_at_each_limit_but_not_in_between() {
        let mut h = Harness::new();
        // Top limit: wheel up goes to the page, wheel down scrolls the list.
        assert!(!h.send(wheel(lines(0.0, 1.0)), Some(INSIDE)));
        assert!(h.send(wheel(lines(0.0, -1.0)), Some(INSIDE)));
        assert_eq!(h.offset(), 60.0);
        // Mid-list: both directions belong to the list.
        assert!(h.send(wheel(lines(0.0, 1.0)), Some(INSIDE)));
        assert!(h.send(wheel(lines(0.0, -1.0)), Some(INSIDE)));
        // Run to the bottom (max offset is 200): the list's transaction would keep capturing,
        // but the chain hands the notch to the page the moment the limit is reached.
        for _ in 0..4 {
            h.send(wheel(lines(0.0, -1.0)), Some(INSIDE));
        }
        assert_eq!(h.offset(), 200.0);
        assert!(!h.send(wheel(lines(0.0, -1.0)), Some(INSIDE)));
        // ... while wheel up scrolls back.
        assert!(h.send(wheel(lines(0.0, 1.0)), Some(INSIDE)));
        assert_eq!(h.offset(), 140.0);
    }

    #[test]
    fn the_wheel_ignores_a_cursor_outside_the_list() {
        let mut h = Harness::new();
        // The chain's bounds are the list's: a cursor beside or below it never scrolls it, and
        // an absent cursor does not either.
        assert!(!h.send(wheel(lines(0.0, -1.0)), Some(OUTSIDE)));
        assert!(!h.send(wheel(lines(0.0, -1.0)), None));
        assert_eq!(h.offset(), 0.0);
    }

    #[test]
    fn shift_turns_a_line_notch_horizontal_so_a_vertical_list_leaves_it_alone() {
        if cfg!(target_os = "macos") {
            return;
        }
        let mut h = Harness::new();
        assert!(!h.send(shift(true), None));
        // Vertical wheel with Shift: horizontal movement, nothing for a vertical list to do, so
        // the notch is not captured even mid-list.
        h.send(shift(false), None);
        h.send(wheel(lines(0.0, -1.0)), Some(INSIDE));
        assert_eq!(h.offset(), 60.0);
        h.send(shift(true), None);
        assert!(!h.send(wheel(lines(0.0, -1.0)), Some(INSIDE)));
        assert_eq!(
            h.offset(),
            60.0,
            "Shift + vertical wheel must not move the list"
        );
        // Pixel deltas (precision touchpads) ignore Shift.
        assert!(h.send(
            wheel(mouse::ScrollDelta::Pixels { x: 0.0, y: -30.0 }),
            Some(INSIDE)
        ));
        assert_eq!(h.offset(), 90.0);
        // Releasing Shift restores normal scrolling.
        h.send(shift(false), None);
        assert!(h.send(wheel(lines(0.0, -1.0)), Some(INSIDE)));
        assert_eq!(h.offset(), 150.0);
    }
    #[test]
    fn wheel_notches_ease_retarget_and_settle_exactly() {
        use window::RedrawRequest::{NextFrame, Wait};
        let mut h = Harness::with(true);
        let t0 = Instant::now();
        // The notch is captured by the chain and nothing moves until a frame arrives.
        assert!(h.send(wheel(lines(0.0, -1.0)), Some(INSIDE)));
        assert_eq!(h.offset(), 0.0);
        assert_eq!(h.frame(t0 + WHEEL_GLIDE / 2), NextFrame);
        let mid = h.offset();
        assert!(mid > 0.0 && mid < 60.0, "{mid}");
        // A second notch mid-flight retargets the sum (120), continuing from the visible spot.
        assert!(h.send(wheel(lines(0.0, -1.0)), Some(INSIDE)));
        assert_eq!(h.offset(), mid, "retargeting never snaps");
        let _ = h.frame(t0 + WHEEL_GLIDE);
        assert!(h.offset() > mid);
        assert_eq!(h.frame(t0 + Duration::from_secs(5)), Wait);
        assert_eq!(h.offset(), 120.0);
        // Idle: no pending work, no frames requested.
        assert_eq!(h.frame(t0 + Duration::from_secs(6)), Wait);
        assert_eq!(h.offset(), 120.0);
    }

    #[test]
    fn touchpad_pixels_pass_straight_through_and_a_limit_still_chains() {
        let mut h = Harness::with(true);
        assert!(h.send(
            wheel(mouse::ScrollDelta::Pixels { x: 0.0, y: -30.0 }),
            Some(INSIDE)
        ));
        assert_eq!(h.offset(), 30.0, "pixel deltas are never delayed");
        // At the top a wheel-up notch is still handed to the page behind.
        let mut top = Harness::with(true);
        assert!(!top.send(wheel(lines(0.0, 1.0)), Some(INSIDE)));
    }

    #[test]
    fn keyboard_requests_ease_to_pages_ends_and_respect_limits() {
        use window::RedrawRequest::{NextFrame, Wait};
        let mut h = Harness::with(true);
        let t0 = Instant::now();
        h.request(ScrollRequest::Pages(1.0));
        assert_eq!(h.frame(t0), NextFrame);
        assert_eq!(h.frame(t0 + Duration::from_secs(5)), Wait);
        assert_eq!(h.offset(), 90.0, "a page is 90% of the 100 px viewport");
        h.request(ScrollRequest::Bottom);
        let _ = h.frame(t0 + Duration::from_secs(6));
        assert_eq!(h.frame(t0 + Duration::from_secs(12)), Wait);
        assert_eq!(h.offset(), 200.0, "clamped to the scrollable range");
        h.request(ScrollRequest::Top);
        let _ = h.frame(t0 + Duration::from_secs(13));
        let _ = h.frame(t0 + Duration::from_secs(20));
        assert_eq!(h.offset(), 0.0);
    }

    #[test]
    fn relative_requests_before_one_redraw_accumulate_in_order() {
        let mut h = Harness::with(false);
        h.request(ScrollRequest::Pages(1.0));
        h.request(ScrollRequest::Pages(1.0));
        let now = Instant::now();
        let _ = h.frame(now);
        assert_eq!(h.offset(), 180.0);

        h.request(ScrollRequest::Pages(1.0));
        h.request(ScrollRequest::By(-30.0));
        let _ = h.frame(now);
        assert_eq!(h.offset(), 170.0);
    }

    #[test]
    fn enabling_reduce_motion_settles_a_running_glide() {
        use window::RedrawRequest::{NextFrame, Wait};
        let mut h = Harness::with(true);
        let t0 = Instant::now();
        h.request(ScrollRequest::Bottom);
        assert_eq!(h.frame(t0), NextFrame);
        assert_eq!(h.frame(t0 + JUMP_GLIDE / 3), NextFrame);
        assert!(h.offset() < 200.0);

        let element = Harness::element(false);
        h.tree.diff(&element);
        h.element = element;
        assert_eq!(h.frame(t0 + JUMP_GLIDE / 2), Wait);
        assert_eq!(h.offset(), 200.0);
    }

    #[test]
    fn reduce_motion_lands_on_the_final_offset_without_requesting_frames() {
        use window::RedrawRequest::Wait;
        let mut h = Harness::with(false);
        h.request(ScrollRequest::Bottom);
        let t0 = Instant::now();
        assert_eq!(h.frame(t0), Wait, "no animation frames under Reduce Motion");
        assert_eq!(h.offset(), 200.0);
        h.request(ScrollRequest::By(-50.0));
        assert_eq!(h.frame(t0), Wait);
        assert_eq!(h.offset(), 150.0);
    }

    #[test]
    fn someone_else_moving_the_list_stops_the_glide() {
        use window::RedrawRequest::{NextFrame, Wait};
        let mut h = Harness::with(true);
        let t0 = Instant::now();
        h.request(ScrollRequest::Bottom);
        assert_eq!(h.frame(t0), NextFrame);
        // A scrollbar drag (or a programmatic jump) lands far from where the glide put it.
        h.jump_to(10.0);
        assert_eq!(h.frame(t0 + Duration::from_millis(30)), Wait);
        assert_eq!(h.offset(), 10.0, "the glide must not fight the user");
    }
}
