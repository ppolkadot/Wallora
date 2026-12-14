use std::any::Any;

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::operation::{self, Focusable, Operation, Outcome, Scrollable};
use iced::advanced::widget::{Id, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, mouse, overlay};
use iced::keyboard::{self, Key, key::Named};
use iced::{Background, Border, Color, Element, Event, Length, Rectangle, Size, Vector};

use crate::theme::{hc, palette};

const FOCUS_GAP_WIDTH: f32 = 2.0;
const FOCUS_RING_WIDTH: f32 = 2.0;
const CIRCLE_FOCUS_GAP_WIDTH: f32 = 1.0;

/// Reveals the focused widget inside each of its vertical scroll viewports.
pub fn reveal_focused<T>() -> impl Operation<T> {
    RevealFocused::default()
}

#[derive(Clone, Copy)]
struct FocusViewport {
    index: usize,
    bounds: Rectangle,
    offset: f32,
    max_offset: f32,
}

#[derive(Default)]
struct RevealFocused {
    viewport_count: usize,
    pending: Option<FocusViewport>,
    ancestors: Vec<FocusViewport>,
    offsets: Vec<(usize, f32)>,
}

impl<T> Operation<T> for RevealFocused {
    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        self.pending = Some(FocusViewport {
            index: self.viewport_count,
            bounds,
            offset: translation.y,
            max_offset: (content_bounds.height - bounds.height).max(0.0),
        });
        self.viewport_count += 1;
    }

    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation<T>)) {
        // Iced calls scrollable immediately before traversing that widget's content.
        let viewport = self.pending.take();
        self.ancestors.extend(viewport);
        visit(self);
        if viewport.is_some() {
            self.ancestors.pop();
        }
    }

    fn focusable(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        if !state.is_focused() {
            return;
        }

        let ring = FOCUS_GAP_WIDTH + FOCUS_RING_WIDTH;
        let mut top = bounds.y - ring;
        let mut bottom = bounds.y + bounds.height + ring;
        for viewport in self.ancestors.iter().rev() {
            let visible_top = top - viewport.offset;
            let visible_bottom = bottom - viewport.offset;
            let viewport_bottom = viewport.bounds.y + viewport.bounds.height;
            let delta = if visible_top < viewport.bounds.y || bottom - top > viewport.bounds.height
            {
                visible_top - viewport.bounds.y
            } else {
                (visible_bottom - viewport_bottom).max(0.0)
            };
            let offset = (viewport.offset + delta).clamp(0.0, viewport.max_offset);
            if (offset - viewport.offset).abs() > f32::EPSILON {
                self.offsets.push((viewport.index, offset));
            }
            top -= offset;
            bottom -= offset;
        }
    }

    fn finish(&self) -> Outcome<T> {
        if self.offsets.is_empty() {
            Outcome::None
        } else {
            // The second pass can mutate the ancestor states. Traversal order identifies
            // scrollables that intentionally have no public widget ID.
            Outcome::Chain(Box::new(ApplyFocusOffsets {
                offsets: self.offsets.clone(),
                index: 0,
            }))
        }
    }
}

struct ApplyFocusOffsets {
    offsets: Vec<(usize, f32)>,
    index: usize,
}

impl<T> Operation<T> for ApplyFocusOffsets {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation<T>)) {
        visit(self);
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        _bounds: Rectangle,
        _content_bounds: Rectangle,
        _translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        if let Some((_, offset)) = self.offsets.iter().find(|(index, _)| *index == self.index) {
            state.scroll_to(operation::scrollable::AbsoluteOffset {
                x: None,
                y: Some(*offset),
            });
        }
        self.index += 1;
    }
}

#[derive(Debug, Clone)]
enum FocusMode<Message> {
    SelfManaged {
        id: Id,
        enabled: bool,
        focus_on_click: bool,
        on_activate: Option<Message>,
    },
    ObserveChild,
}

#[derive(Debug, Default)]
struct FocusState {
    id: Option<Id>,
    focused: bool,
    command_held: bool,
    /// When the Control latch was last set, so a fresh latch is trusted over the OS poll.
    command_latched_at: Option<std::time::Instant>,
}

/// A latch younger than this is trusted without asking the OS. A precision touchpad pinch
/// delivers Control down, the wheel notch and Control up in one burst, and by the time the wheel
/// event is handled the OS key state may already read "up". A genuinely stuck latch is old.
#[cfg(not(test))]
const COMMAND_LATCH_GRACE: std::time::Duration = std::time::Duration::from_millis(400);
/// Tests drive events back to back, so a stale latch is modelled by a zero grace.
#[cfg(test)]
const COMMAND_LATCH_GRACE: std::time::Duration = std::time::Duration::ZERO;

impl Focusable for FocusState {
    fn is_focused(&self) -> bool {
        self.focused
    }

    fn focus(&mut self) {
        self.focused = true;
    }

    fn unfocus(&mut self) {
        self.focused = false;
    }
}

struct ObserveChildOp<'a, T> {
    inner: &'a mut dyn Operation<T>,
    observed: &'a mut bool,
}

impl<T> Operation<T> for ObserveChildOp<'_, T> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
        self.inner.traverse(&mut |child_op| {
            let mut proxy = ObserveChildOp {
                inner: child_op,
                observed: self.observed,
            };
            operate(&mut proxy);
        });
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        self.inner.container(id, bounds);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        state: &mut dyn operation::Scrollable,
    ) {
        self.inner
            .scrollable(id, bounds, content_bounds, translation, state);
    }

    fn focusable(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        self.inner.focusable(id, bounds, state);
        *self.observed |= state.is_focused();
    }

    fn text_input(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        state: &mut dyn operation::TextInput,
    ) {
        self.inner.text_input(id, bounds, state);
    }

    fn text(&mut self, id: Option<&Id>, bounds: Rectangle, text: &str) {
        self.inner.text(id, bounds, text);
    }

    fn custom(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn Any) {
        self.inner.custom(id, bounds, state);
    }
}

struct ProbeChildFocus {
    focused: bool,
}

impl Operation<()> for ProbeChildFocus {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<()>)) {
        operate(self);
    }

    fn focusable(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Focusable) {
        if state.is_focused() {
            self.focused = true;
        }
    }
}

/// Reusable focus wrapper for Iced 0.14 widgets.
///
/// Renders a `2 px` `#F7B120` focus ring over a `2 px` `#1E1C1A` separation gap when focused,
/// participates in `Operation::focusable` traversal, and maps keyboard `Enter`/`Space` to
/// `on_activate` without double-activating pointer clicks.
pub struct FocusRing<'a, Message, Theme = iced::Theme, Renderer = iced::Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    mode: FocusMode<Message>,
    radius: f32,
    circle: Option<f32>,
    on_command_wheel: Option<fn(f32) -> Message>,
    adjustment: Option<(Message, Message)>,
}

impl<'a, Message, Theme, Renderer> FocusRing<'a, Message, Theme, Renderer> {
    fn enabled_id(&self) -> Option<&Id> {
        match &self.mode {
            FocusMode::SelfManaged {
                id, enabled: true, ..
            } => Some(id),
            _ => None,
        }
    }

    pub fn new(id: Id, content: impl Into<Element<'a, Message, Theme, Renderer>>) -> Self {
        Self {
            content: content.into(),
            mode: FocusMode::SelfManaged {
                id,
                enabled: true,
                focus_on_click: false,
                on_activate: None,
            },
            radius: 6.0,
            circle: None,
            on_command_wheel: None,
            adjustment: None,
        }
    }

    /// Observes a child widget that already registers its own `Operation::focusable` (such as
    /// `text_input`) so the shared outer focus ring renders without introducing a duplicate Tab stop.
    pub fn observe_child(content: impl Into<Element<'a, Message, Theme, Renderer>>) -> Self {
        Self {
            content: content.into(),
            mode: FocusMode::ObserveChild,
            radius: 6.0,
            circle: None,
            on_command_wheel: None,
            adjustment: None,
        }
    }

    pub fn on_activate(mut self, message: Message) -> Self {
        if let FocusMode::SelfManaged { on_activate, .. } = &mut self.mode {
            *on_activate = Some(message);
        }
        self
    }

    pub fn on_activate_maybe(mut self, message: Option<Message>) -> Self {
        if let FocusMode::SelfManaged {
            enabled,
            on_activate,
            ..
        } = &mut self.mode
        {
            *enabled = message.is_some();
            *on_activate = message;
        }
        self
    }

    pub fn enabled(mut self, is_enabled: bool) -> Self {
        if let FocusMode::SelfManaged { enabled, .. } = &mut self.mode {
            *enabled = is_enabled;
        }
        self
    }

    pub fn focus_on_click(mut self, allow: bool) -> Self {
        if let FocusMode::SelfManaged { focus_on_click, .. } = &mut self.mode {
            *focus_on_click = allow;
        }
        self
    }

    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = radius.max(0.0);
        self
    }

    /// Draws a circular ring hugging a centred disc of `diameter` instead of a rounded rectangle
    /// around the whole control, for round controls that have a larger hit target.
    pub fn circle(mut self, diameter: f32) -> Self {
        self.circle = Some(diameter.max(0.0));
        self
    }

    /// Handles a vertical command-wheel gesture before the wrapped scrollable.
    pub fn on_command_wheel(mut self, message: fn(f32) -> Message) -> Self {
        self.on_command_wheel = Some(message);
        self
    }

    /// Gives a slider a keyboard adjustment while it owns focus.
    pub fn on_arrow_adjust(mut self, decrease: Message, increase: Message) -> Self {
        self.adjustment = Some((decrease, increase));
        self
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for FocusRing<'_, Message, Theme, Renderer>
where
    Message: Clone,
    Theme: iced::theme::Base,
    Renderer: iced::advanced::Renderer,
{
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

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<FocusState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(FocusState {
            id: self.enabled_id().cloned(),
            ..FocusState::default()
        })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        let state = tree.state.downcast_mut::<FocusState>();
        if state.id.as_ref() != self.enabled_id() {
            state.id = self.enabled_id().cloned();
            state.focused = false;
        }
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let state = tree.state.downcast_mut::<FocusState>();
        match &self.mode {
            FocusMode::SelfManaged { id, enabled, .. } => {
                if *enabled {
                    operation.focusable(Some(id), layout.bounds(), state);
                } else {
                    state.focused = false;
                }
                operation.traverse(&mut |op| {
                    self.content.as_widget_mut().operate(
                        &mut tree.children[0],
                        layout,
                        renderer,
                        op,
                    );
                });
            }
            FocusMode::ObserveChild => {
                let mut observed = false;
                let mut proxy = ObserveChildOp {
                    inner: operation,
                    observed: &mut observed,
                };
                self.content.as_widget_mut().operate(
                    &mut tree.children[0],
                    layout,
                    renderer,
                    &mut proxy,
                );
                state.focused = observed;
            }
        }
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
        let state = tree.state.downcast_mut::<FocusState>();
        if let Some((decrease, increase)) = &self.adjustment
            && state.focused
            && !shell.is_event_captured()
            && let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event
            && modifiers.is_empty()
        {
            let message = match key {
                Key::Named(Named::ArrowLeft | Named::ArrowDown) => Some(decrease),
                Key::Named(Named::ArrowRight | Named::ArrowUp) => Some(increase),
                _ => None,
            };
            if let Some(message) = message {
                shell.publish(message.clone());
                shell.capture_event();
                return;
            }
        }
        if let Some(on_wheel) = self.on_command_wheel {
            // `command_held` is latched from window events and a lost release would leave it set
            // forever, turning every plain wheel notch over the grid into a zoom that the
            // scrollable never sees. Ask the OS before trusting the latch.
            if state.command_held
                && matches!(event, Event::Mouse(mouse::Event::WheelScrolled { .. }))
                && state
                    .command_latched_at
                    .is_none_or(|at| at.elapsed() > COMMAND_LATCH_GRACE)
                && !control_key_down()
            {
                state.command_held = false;
            }
            match event {
                Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                    state.command_held = modifiers.command();
                    state.command_latched_at = state.command_held.then(std::time::Instant::now);
                }
                Event::Window(iced::window::Event::Unfocused) => state.command_held = false,
                Event::Mouse(mouse::Event::WheelScrolled { delta })
                    if state.command_held
                        && cursor.is_over(layout.bounds())
                        && cursor.is_over(*viewport)
                        && !shell.is_event_captured() =>
                {
                    let y = match *delta {
                        mouse::ScrollDelta::Lines { y, .. }
                        | mouse::ScrollDelta::Pixels { y, .. } => y,
                    };
                    if y.abs() > f32::EPSILON {
                        shell.publish(on_wheel(y));
                        shell.capture_event();
                        return;
                    }
                }
                _ => {}
            }
        }
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event {
            match &self.mode {
                FocusMode::SelfManaged {
                    enabled,
                    focus_on_click,
                    ..
                } => {
                    if *enabled && *focus_on_click && cursor.is_over(layout.bounds()) {
                        state.focused = true;
                        shell.request_redraw();
                    } else if state.focused {
                        state.focused = false;
                        shell.request_redraw();
                    }
                }
                FocusMode::ObserveChild => {}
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

        match &self.mode {
            FocusMode::SelfManaged {
                enabled,
                on_activate,
                ..
            } => {
                if *enabled
                    && state.focused
                    && !shell.is_event_captured()
                    && let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) =
                        event
                    && !modifiers.control()
                    && !modifiers.alt()
                    && !modifiers.logo()
                    && matches!(key, Key::Named(Named::Enter | Named::Space))
                    && let Some(msg) = on_activate
                {
                    shell.publish(msg.clone());
                    shell.capture_event();
                }
            }
            FocusMode::ObserveChild => {
                let mut probe = ProbeChildFocus { focused: false };
                self.content.as_widget_mut().operate(
                    &mut tree.children[0],
                    layout,
                    renderer,
                    &mut probe,
                );
                if state.focused != probe.focused {
                    state.focused = probe.focused;
                    shell.request_redraw();
                }
            }
        }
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

        let state = tree.state.downcast_ref::<FocusState>();
        if state.focused {
            // Unlike a single outline, a black gap plus a bright outer ring is visible on
            // a filled highlight, a bright photograph, or an opaque dark panel.
            let high_contrast = theme.palette().is_some_and(|p| p.primary == hc::HIGHLIGHT);
            let (gap_ink, ring_ink) = if high_contrast {
                (hc::FACE, hc::HOTLIGHT)
            } else {
                (palette::CANVAS, palette::WARNING)
            };
            let (bounds, gap_width, radius) = match self.circle {
                Some(diameter) => {
                    // Tight ring for round controls: 1 px separation gap, then the 2 px ring.
                    let area = layout.bounds();
                    let disc = Rectangle {
                        x: (area.x + (area.width - diameter) / 2.0).round(),
                        y: (area.y + (area.height - diameter) / 2.0).round(),
                        width: diameter,
                        height: diameter,
                    };
                    (disc, CIRCLE_FOCUS_GAP_WIDTH, diameter / 2.0)
                }
                None => (layout.bounds(), FOCUS_GAP_WIDTH, self.radius),
            };
            let gap_bounds = bounds.expand(gap_width);
            let ring_bounds = bounds.expand(gap_width + FOCUS_RING_WIDTH);

            // Quad borders draw inside `bounds`, so outer rings expand cleanly around the child.
            renderer.fill_quad(
                Quad {
                    bounds: gap_bounds,
                    border: Border {
                        color: gap_ink,
                        width: gap_width,
                        radius: (radius + gap_width).into(),
                    },
                    ..Quad::default()
                },
                Background::Color(Color::TRANSPARENT),
            );
            renderer.fill_quad(
                Quad {
                    bounds: ring_bounds,
                    border: Border {
                        color: ring_ink,
                        width: FOCUS_RING_WIDTH,
                        radius: (radius + gap_width + FOCUS_RING_WIDTH).into(),
                    },
                    ..Quad::default()
                },
                Background::Color(Color::TRANSPARENT),
            );
        }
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

impl<'a, Message, Theme, Renderer> From<FocusRing<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: Clone + 'a,
    Theme: iced::theme::Base + 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(ring: FocusRing<'a, Message, Theme, Renderer>) -> Self {
        Self::new(ring)
    }
}

/// Wraps an Iced `button` in a [`FocusRing`] using the same `Message` for pointer press and
/// keyboard `Enter`/`Space` activation so focus order and activation stay unified.
pub fn focusable_button<'a, Message, Theme, Renderer>(
    id: Id,
    button: iced::widget::Button<'a, Message, Theme, Renderer>,
    on_activate: Option<Message>,
) -> Element<'a, Message, Theme, Renderer>
where
    Message: Clone + 'a,
    Theme: iced::theme::Base + iced::widget::button::Catalog + 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    focusable_button_with_radius(id, button, on_activate, 9.0)
}

/// Variant of [`focusable_button`] allowing pill (`999.0`), card (`12.0`/`14.0`), or segmented (`7.0`) radii.
pub fn focusable_button_with_radius<'a, Message, Theme, Renderer>(
    id: Id,
    button: iced::widget::Button<'a, Message, Theme, Renderer>,
    on_activate: Option<Message>,
    radius: f32,
) -> Element<'a, Message, Theme, Renderer>
where
    Message: Clone + 'a,
    Theme: iced::theme::Base + iced::widget::button::Catalog + 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    let button = match &on_activate {
        Some(msg) => button.on_press(msg.clone()),
        None => button,
    };
    FocusRing::new(id, button)
        .on_activate_maybe(on_activate)
        .radius(radius)
        .into()
}

enum FrameMode {
    Inert(bool),
    Collapsed(bool),
    Reflow {
        compact: bool,
        move_state: fn(&mut Tree, bool),
    },
}

struct ReflowState(bool);
struct VisibilityState(bool);

/// Whether the OS still reports Control as down. Unknown platforms trust the event latch.
#[cfg(not(test))]
fn control_key_down() -> bool {
    wallora_windows::control_key_down().unwrap_or(true)
}

#[cfg(test)]
thread_local! {
    /// Test override for the OS Control state; `None` trusts the event latch.
    pub(crate) static TEST_CONTROL_KEY: std::cell::Cell<Option<bool>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn control_key_down() -> bool {
    TEST_CONTROL_KEY.with(std::cell::Cell::get).unwrap_or(true)
}

/// Keeps a view's widget state while its visibility or layout changes.
pub struct ViewFrame<'a, Message, Theme = iced::Theme, Renderer = iced::Renderer> {
    mode: FrameMode,
    content: Element<'a, Message, Theme, Renderer>,
}

impl<'a, Message, Theme, Renderer> ViewFrame<'a, Message, Theme, Renderer> {
    /// Keeps focus by ID across shell updates and isolates the background under a modal.
    pub fn inert(inert: bool, content: impl Into<Element<'a, Message, Theme, Renderer>>) -> Self {
        Self {
            mode: FrameMode::Inert(inert),
            content: content.into(),
        }
    }

    pub fn collapsed(collapsed: bool, content: Element<'a, Message, Theme, Renderer>) -> Self {
        Self {
            mode: FrameMode::Collapsed(collapsed),
            content,
        }
    }

    pub fn reflow(
        compact: bool,
        content: Element<'a, Message, Theme, Renderer>,
        move_state: fn(&mut Tree, bool),
    ) -> Self {
        Self {
            mode: FrameMode::Reflow {
                compact,
                move_state,
            },
            content,
        }
    }

    fn is_collapsed(&self) -> bool {
        matches!(self.mode, FrameMode::Collapsed(true))
    }

    fn blocks_interaction(&self) -> bool {
        matches!(self.mode, FrameMode::Inert(true)) || self.is_collapsed()
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for ViewFrame<'_, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    fn size(&self) -> Size<Length> {
        if self.is_collapsed() {
            Size::new(Length::Shrink, Length::Shrink)
        } else {
            self.content.as_widget().size()
        }
    }

    fn size_hint(&self) -> Size<Length> {
        if self.is_collapsed() {
            self.size()
        } else {
            self.content.as_widget().size_hint()
        }
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        if self.is_collapsed() {
            return layout::Node::new(Size::ZERO);
        }
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn tag(&self) -> tree::Tag {
        match self.mode {
            FrameMode::Reflow { .. } => tree::Tag::of::<ReflowState>(),
            FrameMode::Collapsed(_) => tree::Tag::of::<VisibilityState>(),
            FrameMode::Inert(_) => tree::Tag::of::<FrameMode>(),
        }
    }

    fn state(&self) -> tree::State {
        match self.mode {
            FrameMode::Reflow { compact, .. } => tree::State::new(ReflowState(compact)),
            FrameMode::Collapsed(collapsed) => tree::State::new(VisibilityState(collapsed)),
            FrameMode::Inert(_) => tree::State::None,
        }
    }

    fn diff(&self, tree: &mut Tree) {
        let focus_to_keep = match self.mode {
            FrameMode::Reflow {
                compact,
                move_state,
            } => {
                let previous = tree.state.downcast_mut::<ReflowState>();
                if previous.0 != compact {
                    move_state(&mut tree.children[0], compact);
                    previous.0 = compact;
                }
                None
            }
            FrameMode::Inert(false) => focused_ring_id(&tree.children[0]).cloned(),
            FrameMode::Collapsed(collapsed) => {
                tree.state.downcast_mut::<VisibilityState>().0 = collapsed;
                None
            }
            FrameMode::Inert(true) => None,
        };
        let child = &mut tree.children[0];
        child.diff(&self.content);
        if let Some(id) = focus_to_keep {
            // Chrome and route controls can move to a different parent. Match their
            // logical ID so positional diffing cannot hand focus to a different action.
            restore_focus_ring(child, &id);
        } else if matches!(self.mode, FrameMode::Inert(true)) {
            clear_focus_rings(child);
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if self.blocks_interaction() {
            return;
        }
        let child = &mut tree.children[0];
        if matches!(self.mode, FrameMode::Inert(false)) {
            let mut visible_focus = false;
            let mut observer = ObserveChildOp {
                inner: operation,
                observed: &mut visible_focus,
            };
            self.content
                .as_widget_mut()
                .operate(child, layout, renderer, &mut observer);
            if visible_focus {
                // A pane hidden by reflow may recover its old focus only until
                // a visible control takes ownership, including through a task.
                clear_dormant_focus_rings(child);
            }
        } else {
            self.content
                .as_widget_mut()
                .operate(child, layout, renderer, operation);
        }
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
        if self.is_collapsed() {
            // Release dormant Inspector focus once the user interacts with the visible UI.
            if matches!(
                event,
                Event::Keyboard(keyboard::Event::KeyPressed { .. })
                    | Event::Mouse(mouse::Event::ButtonPressed(_))
            ) {
                clear_focus_rings(&mut tree.children[0]);
            }
            return;
        }
        if !self.blocks_interaction()
            || matches!(
                event,
                Event::Keyboard(keyboard::Event::ModifiersChanged(_))
                    | Event::Window(iced::window::Event::Unfocused)
            )
        {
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
        if self.is_collapsed() {
            return;
        }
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
        if self.blocks_interaction() {
            mouse::Interaction::None
        } else {
            self.content.as_widget().mouse_interaction(
                &tree.children[0],
                layout,
                cursor,
                viewport,
                renderer,
            )
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        if self.blocks_interaction() {
            None
        } else {
            self.content.as_widget_mut().overlay(
                &mut tree.children[0],
                layout,
                renderer,
                viewport,
                translation,
            )
        }
    }
}

fn clear_focus_rings(tree: &mut Tree) {
    if tree.tag == tree::Tag::of::<FocusState>() {
        tree.state.downcast_mut::<FocusState>().focused = false;
    }
    tree.children.iter_mut().for_each(clear_focus_rings);
}

fn focused_ring_id(tree: &Tree) -> Option<&Id> {
    if tree.tag == tree::Tag::of::<FocusState>() {
        let state = tree.state.downcast_ref::<FocusState>();
        if state.focused && state.id.is_some() {
            return state.id.as_ref();
        }
    }
    tree.children.iter().find_map(focused_ring_id)
}

fn restore_focus_ring(tree: &mut Tree, id: &Id) -> bool {
    if tree.tag == tree::Tag::of::<FocusState>() {
        let state = tree.state.downcast_mut::<FocusState>();
        if state.id.as_ref() == Some(id) {
            state.focus();
            return true;
        }
    }
    tree.children
        .iter_mut()
        .any(|child| restore_focus_ring(child, id))
}

fn clear_dormant_focus_rings(tree: &mut Tree) {
    if tree.tag == tree::Tag::of::<VisibilityState>()
        && tree.state.downcast_ref::<VisibilityState>().0
    {
        clear_focus_rings(tree);
    } else {
        tree.children.iter_mut().for_each(clear_dormant_focus_rings);
    }
}

impl<'a, Message, Theme, Renderer> From<ViewFrame<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(frame: ViewFrame<'a, Message, Theme, Renderer>) -> Self {
        Self::new(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::Renderer as _;
    use iced::advanced::clipboard::Null as NullClipboard;
    use iced::advanced::renderer::{Headless, Style as RendererStyle};
    use iced::advanced::widget::operation::focusable;
    use iced::keyboard::Modifiers;
    use iced::widget::{button, column, container, scrollable, stack, text, text_input};
    use iced::{Font, Pixels, Theme};

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum TestMsg {
        First,
        InputChanged(String),
        Second,
        Backdrop,
        OverlayItem,
    }

    fn run_headless_renderer() -> iced::Renderer {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime")
            .block_on(<iced::Renderer as Headless>::new(
                Font::default(),
                Pixels(16.0),
                Some("tiny-skia"),
            ))
            .expect("tiny-skia headless renderer")
    }

    fn run_op<T: Send + 'static>(
        element: &mut Element<'_, TestMsg>,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        bounds: Size,
        op: impl Operation<T> + 'static,
    ) -> Option<T> {
        let mut current: Box<dyn Operation<T>> = Box::new(op);
        loop {
            let node = element.as_widget_mut().layout(
                tree,
                renderer,
                &layout::Limits::new(Size::ZERO, bounds),
            );
            {
                let mut erased = operation::black_box(current.as_mut());
                element
                    .as_widget_mut()
                    .operate(tree, Layout::new(&node), renderer, &mut erased);
            }
            match current.finish() {
                operation::Outcome::None => return None,
                operation::Outcome::Some(value) => return Some(value),
                operation::Outcome::Chain(next) => current = next,
            }
        }
    }

    fn send_event(
        element: &mut Element<'_, TestMsg>,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        bounds: Size,
        event: Event,
        cursor: mouse::Cursor,
    ) -> Vec<TestMsg> {
        let node = element.as_widget_mut().layout(
            tree,
            renderer,
            &layout::Limits::new(Size::ZERO, bounds),
        );
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        let mut clipboard = NullClipboard;
        element.as_widget_mut().update(
            tree,
            &event,
            Layout::new(&node),
            cursor,
            renderer,
            &mut clipboard,
            &mut shell,
            &Rectangle::with_size(bounds),
        );
        messages
    }

    #[test]
    fn focus_ring_supports_tab_shift_tab_and_single_enter_space_activation() {
        let mut renderer = run_headless_renderer();
        let first_id = Id::new("first");
        let disabled_id = Id::new("disabled");
        let input_id = Id::new("search_input");
        let gallery_id = Id::new("gallery");
        let second_id = Id::new("second");

        let build = || -> Element<'static, TestMsg> {
            container(
                column![
                    FocusRing::new(
                        first_id.clone(),
                        button(text("First")).on_press(TestMsg::First),
                    )
                    .on_activate(TestMsg::First),
                    FocusRing::new(disabled_id.clone(), button(text("Disabled")))
                        .on_activate_maybe(None),
                    FocusRing::observe_child(
                        text_input("Search...", "")
                            .id(input_id.clone())
                            .on_input(TestMsg::InputChanged),
                    ),
                    FocusRing::new(
                        gallery_id.clone(),
                        scrollable(column![text("Tile 1"), text("Tile 2")]).height(80),
                    ),
                    FocusRing::new(
                        second_id.clone(),
                        button(text("Second")).on_press(TestMsg::Second),
                    )
                    .on_activate(TestMsg::Second),
                ]
                .spacing(10),
            )
            .padding(16)
            .into()
        };

        let bounds = Size::new(400.0, 320.0);
        let mut ui = build();
        let mut tree = Tree::new(&ui);

        // Start unfocused, Tab through First -> Input -> Gallery -> Second (skipping Disabled).
        assert_eq!(
            run_op(
                &mut ui,
                &mut tree,
                &renderer,
                bounds,
                focusable::find_focused()
            ),
            None
        );

        run_op(
            &mut ui,
            &mut tree,
            &renderer,
            bounds,
            focusable::focus_next::<()>(),
        );
        assert_eq!(
            run_op(
                &mut ui,
                &mut tree,
                &renderer,
                bounds,
                focusable::find_focused()
            ),
            Some(first_id.clone())
        );

        // Enter & Space activate First once without duplicating.
        let enter_msgs = send_event(
            &mut ui,
            &mut tree,
            &renderer,
            bounds,
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Enter),
                modified_key: Key::Named(Named::Enter),
                physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Enter),
                location: keyboard::Location::Standard,
                modifiers: Modifiers::empty(),
                text: None,
                repeat: false,
            }),
            mouse::Cursor::Unavailable,
        );
        assert_eq!(enter_msgs, vec![TestMsg::First]);

        let space_msgs = send_event(
            &mut ui,
            &mut tree,
            &renderer,
            bounds,
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Space),
                modified_key: Key::Named(Named::Space),
                physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Space),
                location: keyboard::Location::Standard,
                modifiers: Modifiers::empty(),
                text: Some(" ".into()),
                repeat: false,
            }),
            mouse::Cursor::Unavailable,
        );
        assert_eq!(space_msgs, vec![TestMsg::First]);

        // Next stops: Disabled skipped -> Search input -> single Gallery stop -> Second.
        run_op(
            &mut ui,
            &mut tree,
            &renderer,
            bounds,
            focusable::focus_next::<()>(),
        );
        assert_eq!(
            run_op(
                &mut ui,
                &mut tree,
                &renderer,
                bounds,
                focusable::find_focused()
            ),
            Some(input_id.clone())
        );

        // Typing Space in text input updates text input without activating First or Second.
        let typed = send_event(
            &mut ui,
            &mut tree,
            &renderer,
            bounds,
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Space),
                modified_key: Key::Named(Named::Space),
                physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Space),
                location: keyboard::Location::Standard,
                modifiers: Modifiers::empty(),
                text: Some(" ".into()),
                repeat: false,
            }),
            mouse::Cursor::Unavailable,
        );
        assert_eq!(typed, vec![TestMsg::InputChanged(" ".to_string())]);

        run_op(
            &mut ui,
            &mut tree,
            &renderer,
            bounds,
            focusable::focus_next::<()>(),
        );
        assert_eq!(
            run_op(
                &mut ui,
                &mut tree,
                &renderer,
                bounds,
                focusable::find_focused()
            ),
            Some(gallery_id.clone())
        );

        run_op(
            &mut ui,
            &mut tree,
            &renderer,
            bounds,
            focusable::focus_next::<()>(),
        );
        assert_eq!(
            run_op(
                &mut ui,
                &mut tree,
                &renderer,
                bounds,
                focusable::find_focused()
            ),
            Some(second_id.clone())
        );

        // Shift+Tab walks backward symmetrically.
        run_op(
            &mut ui,
            &mut tree,
            &renderer,
            bounds,
            focusable::focus_previous::<()>(),
        );
        assert_eq!(
            run_op(
                &mut ui,
                &mut tree,
                &renderer,
                bounds,
                focusable::find_focused()
            ),
            Some(gallery_id)
        );

        // Render and verify `#FFD60A` Apple focus ring pixels exist in the screenshot!
        let node = ui.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, bounds),
        );
        ui.as_widget().draw(
            &tree,
            &mut renderer,
            &Theme::Dark,
            &RendererStyle::default(),
            Layout::new(&node),
            mouse::Cursor::Unavailable,
            &Rectangle::with_size(bounds),
        );
        let pixels = renderer.screenshot(Size::new(400, 320), 1.0, palette::CANVAS);
        let has_focus_ring = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[0] >= 245 && px[1] >= 205 && px[1] <= 225 && px[2] <= 30);
        assert!(has_focus_ring, "expected #FFD60A focus ring in screenshot");

        renderer.reset(Rectangle::with_size(bounds));
        ui.as_widget().draw(
            &tree,
            &mut renderer,
            &crate::theme::wallora_high_contrast_theme(),
            &RendererStyle::default(),
            Layout::new(&node),
            mouse::Cursor::Unavailable,
            &Rectangle::with_size(bounds),
        );
        let hc_pixels = renderer.screenshot(Size::new(400, 320), 1.0, hc::FACE);
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .zip(hc_pixels.as_chunks::<4>().0)
                .any(|(normal, high)| normal[..3] == [255, 214, 10] && high[..3] == [255, 255, 0]),
            "the same focused edge uses the high-contrast hotlight, not the normal warning color"
        );
    }

    #[test]
    fn inert_isolates_background_during_overlay_and_restores_focus_to_trigger() {
        let renderer = run_headless_renderer();
        let bg_id = Id::new("bg_btn");
        let overlay_id = Id::new("overlay_btn");
        let bounds = Size::new(400.0, 260.0);

        let build = |overlay_open: bool| -> Element<'static, TestMsg> {
            let base = container(
                FocusRing::new(
                    bg_id.clone(),
                    button(text("Trigger")).on_press(TestMsg::First),
                )
                .on_activate(TestMsg::First),
            )
            .padding(16);

            if overlay_open {
                stack![
                    ViewFrame::inert(true, base),
                    container(
                        column![
                            button(text("Scrim")).on_press(TestMsg::Backdrop),
                            FocusRing::new(
                                overlay_id.clone(),
                                button(text("Inside")).on_press(TestMsg::OverlayItem),
                            )
                            .on_activate(TestMsg::OverlayItem),
                        ]
                        .spacing(8)
                    )
                    .padding(24),
                ]
                .into()
            } else {
                ViewFrame::inert(false, base).into()
            }
        };

        let mut ui = build(true);
        let mut tree = Tree::new(&ui);
        run_op(
            &mut ui,
            &mut tree,
            &renderer,
            bounds,
            focusable::focus_next::<()>(),
        );
        assert_eq!(
            run_op(
                &mut ui,
                &mut tree,
                &renderer,
                bounds,
                focusable::find_focused()
            ),
            Some(overlay_id.clone())
        );

        // Dismiss overlay and restore focus to trigger ID.
        let mut ui_closed = build(false);
        let mut closed_tree = Tree::new(&ui_closed);
        run_op(
            &mut ui_closed,
            &mut closed_tree,
            &renderer,
            bounds,
            focusable::focus::<()>(bg_id.clone()),
        );
        assert_eq!(
            run_op(
                &mut ui_closed,
                &mut closed_tree,
                &renderer,
                bounds,
                focusable::find_focused(),
            ),
            Some(bg_id)
        );
    }
}
