//! Motion tokens and small retargetable transitions, plus the one-shot native sheet scrim.
//!
//! Every duration, curve and reduced-motion decision in the app comes from this module. Feedback
//! (press, hover, toggle) uses `FEEDBACK`; elements that enter, leave or move use `SHORT`,
//! `MEDIUM` or `LONG`. Exits are shorter than entrances. A spring is reserved for direct
//! manipulation, which Wallora does not have yet, so no spring token exists. State lives with
//! the widget or view that owns the transition and requests frames only while it is active.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::time::{Duration, Instant};
use iced::{Color, Element, Event, Length, Rectangle, Size, mouse, window};

static REDUCED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Records the app's resolved Reduce Motion / High Contrast state for widgets built in `view`.
pub(crate) fn set_reduced(reduced: bool) {
    REDUCED.store(reduced, std::sync::atomic::Ordering::Relaxed);
}

/// Whether motion is switched off: widgets land on their final state at once.
pub(crate) fn reduced() -> bool {
    REDUCED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Press, hover and toggle feedback. Reserved: the button styles are still discrete states.
#[allow(dead_code)]
pub(crate) const FEEDBACK: Duration = Duration::from_millis(120);
/// Small enters: chips, tooltips, indicator moves.
pub(crate) const SHORT: Duration = Duration::from_millis(150);
/// Popovers, sheets, toasts, route changes.
pub(crate) const MEDIUM: Duration = Duration::from_millis(250);
/// Large surfaces that travel a long way. Reserved for the detail transition.
#[allow(dead_code)]
pub(crate) const LONG: Duration = Duration::from_millis(350);
/// Fraction of an entrance that its exit takes: leaving content needs less attention.
const EXIT_RATIO: f32 = 0.6;

/// The shorter exit that pairs with an entrance of `enter`.
#[allow(dead_code)]
pub(crate) fn exit_of(enter: Duration) -> Duration {
    enter.mul_f32(EXIT_RATIO)
}

/// Deceleration for elements that arrive.
pub(crate) fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Acceleration for elements that leave.
pub(crate) fn ease_in(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t
}

/// Symmetric curve for elements that move within the view.
pub(crate) fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// Which easing a transition uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Curve {
    Out,
    /// Exit curve; used by retargeting tests and reserved for overlay exits.
    #[allow(dead_code)]
    In,
    InOut,
}

impl Curve {
    fn apply(self, t: f32) -> f32 {
        match self {
            Self::Out => ease_out(t),
            Self::In => ease_in(t),
            Self::InOut => ease_in_out(t),
        }
    }
}

/// A scalar that glides to a target. Retargeting continues from the value on screen, never from
/// the old start, so reversing mid-flight neither snaps nor queues.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Transition {
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
    curve: Curve,
}

impl Transition {
    pub(crate) fn at(value: f32, now: Instant) -> Self {
        Self {
            from: value,
            to: value,
            start: now,
            duration: Duration::ZERO,
            curve: Curve::Out,
        }
    }

    pub(crate) fn target(&self) -> f32 {
        self.to
    }

    pub(crate) fn value(&self, now: Instant) -> f32 {
        if self.duration.is_zero() {
            return self.to;
        }
        let t =
            now.saturating_duration_since(self.start).as_secs_f32() / self.duration.as_secs_f32();
        self.from + (self.to - self.from) * self.curve.apply(t)
    }

    /// True while the visible value still differs from the target.
    pub(crate) fn is_active(&self, now: Instant) -> bool {
        !self.duration.is_zero()
            && now.saturating_duration_since(self.start) < self.duration
            && (self.from - self.to).abs() > f32::EPSILON
    }

    /// Glide to `to` over `duration`. A zero duration (Reduce Motion) lands immediately. The
    /// duration is scaled by the remaining distance so a half-way reversal is not slower.
    pub(crate) fn retarget(&mut self, to: f32, now: Instant, duration: Duration, curve: Curve) {
        if (to - self.to).abs() <= f32::EPSILON && self.is_active(now) {
            return;
        }
        let current = self.value(now);
        let span = (self.to - self.from).abs().max(f32::EPSILON);
        let travel = ((to - current).abs() / span).clamp(0.0, 1.0);
        self.from = current;
        self.to = to;
        self.start = now;
        self.curve = curve;
        self.duration = if duration.is_zero() || self.from == self.to {
            Duration::ZERO
        } else {
            duration.mul_f32(travel.clamp(0.35, 1.0))
        };
    }

    pub(crate) fn jump(&mut self, value: f32, now: Instant) {
        *self = Self::at(value, now);
    }
}

const SHEET_ENTER: Duration = SHORT;
const EXTRA_SHADE: f32 = 0.10;

struct ModalScrim {
    /// Start at the sheet's contrast-tested background dimming, never at transparent.
    floor: f32,
    instant: bool,
}

struct Entrance {
    start: Instant,
    progress: f32,
}

impl Entrance {
    fn new(start: Instant, instant: bool) -> Self {
        Self {
            start,
            progress: if instant { 1.0 } else { 0.0 },
        }
    }

    /// True only when the visible change still needs another frame.
    fn advance(&mut self, now: Instant, instant: bool) -> bool {
        if instant {
            self.progress = 1.0;
        } else if self.progress < 1.0 {
            let t = (now.saturating_duration_since(self.start).as_secs_f32()
                / SHEET_ENTER.as_secs_f32())
            .clamp(0.0, 1.0);
            // Decelerate to the final shade, with no bounce or backwards time step.
            self.progress = self.progress.max(1.0 - (1.0 - t).powi(3));
        }
        self.progress < 1.0
    }
}

pub(crate) fn modal_scrim<'a, Message: 'a>(
    contrast_floor: f32,
    instant: bool,
) -> Element<'a, Message> {
    Element::new(ModalScrim {
        floor: contrast_floor.clamp(0.0, 1.0),
        instant,
    })
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for ModalScrim {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Entrance>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Entrance::new(Instant::now(), self.instant))
    }

    fn diff(&self, tree: &mut Tree) {
        if self.instant {
            // Toggling the preference back while this sheet remains open must not replay it.
            tree.state.downcast_mut::<Entrance>().progress = 1.0;
        }
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        if let Event::Window(window::Event::RedrawRequested(now)) = event
            && tree
                .state
                .downcast_mut::<Entrance>()
                .advance(*now, self.instant)
        {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let Some(bounds) = layout.bounds().intersection(viewport) else {
            return;
        };
        let p = if self.instant {
            1.0
        } else {
            tree.state.downcast_ref::<Entrance>().progress
        };
        let alpha = self.floor + (1.0 - self.floor).min(EXTRA_SHADE) * p;
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                ..Default::default()
            },
            Color::from_rgba(0.0, 0.0, 0.0, alpha),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::clipboard::Null;
    use iced::advanced::renderer::Headless;

    #[test]
    fn tokens_order_and_exits_are_shorter() {
        assert!(FEEDBACK < SHORT && SHORT < MEDIUM && MEDIUM < LONG);
        for d in [SHORT, MEDIUM, LONG] {
            assert!(exit_of(d) < d);
        }
        assert_eq!((ease_out(0.0), ease_out(1.0)), (0.0, 1.0));
        assert!(ease_out(0.5) > 0.5 && ease_in(0.5) < 0.5);
        assert!((ease_in_out(0.5) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn transition_retargets_from_the_visible_value_without_snapping() {
        let t0 = Instant::now();
        let mut tr = Transition::at(0.0, t0);
        assert!(!tr.is_active(t0));
        tr.retarget(1.0, t0, MEDIUM, Curve::Out);
        assert!(tr.is_active(t0));
        let mid = t0 + MEDIUM / 2;
        let visible = tr.value(mid);
        assert!(visible > 0.5 && visible < 1.0);
        // Reverse half way: starts at what is on screen, then heads to the new target.
        tr.retarget(0.0, mid, MEDIUM, Curve::In);
        assert!((tr.value(mid) - visible).abs() < 1e-6);
        assert!(tr.value(mid + SHORT) < visible);
        assert!(!tr.is_active(mid + MEDIUM * 2));
        assert_eq!(tr.value(mid + MEDIUM * 2), 0.0);
    }

    #[test]
    fn zero_duration_lands_on_the_final_state_and_never_asks_for_frames() {
        let t0 = Instant::now();
        let mut tr = Transition::at(0.0, t0);
        tr.retarget(1.0, t0, Duration::ZERO, Curve::Out);
        assert_eq!(tr.value(t0), 1.0);
        assert!(!tr.is_active(t0));
        // A late frame after a long pause also ends on the target.
        tr.retarget(0.0, t0, MEDIUM, Curve::In);
        assert_eq!(tr.value(t0 + Duration::from_secs(60)), 0.0);
        assert!(!tr.is_active(t0 + Duration::from_secs(60)));
    }

    #[test]
    fn motion_interruptions_and_long_frame_gaps_do_not_restart_the_sheet() {
        let start = Instant::now();
        let mut a = Entrance::new(start, false);
        assert!(a.advance(start, false));
        assert!(a.advance(start + SHEET_ENTER / 2, false));
        assert_eq!(a.progress, 0.875);
        assert!(a.advance(start, false));
        assert_eq!(a.progress, 0.875);
        assert!(!a.advance(start + SHEET_ENTER / 2, true));
        assert!(!a.advance(start + SHEET_ENTER / 2, false));
        assert_eq!(a.progress, 1.0);

        let mut hidden = Entrance::new(start, false);
        assert!(!hidden.advance(start + Duration::from_secs(90), false));
        assert_eq!(hidden.progress, 1.0);
    }

    #[test]
    fn native_scrim_changes_pixels_without_changing_geometry_or_driving_idle_frames() {
        let mut renderer = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(<iced::Renderer as Headless>::new(
                iced::Font::default(),
                iced::Pixels(16.0),
                Some("tiny-skia"),
            ))
            .unwrap();
        let size = Size::new(64.0, 48.0);
        let base = crate::theme::glass::SCRIM_ALPHA;
        let mut el = modal_scrim::<()>(base, false);
        let mut tree = Tree::new(&el);
        let start = tree.state.downcast_ref::<Entrance>().start;
        let limits = layout::Limits::new(Size::ZERO, size);
        let node = el.as_widget_mut().layout(&mut tree, &renderer, &limits);
        let sample = |el: &mut Element<'_, ()>,
                      tree: &mut Tree,
                      renderer: &mut iced::Renderer,
                      at: Instant| {
            use iced::advanced::renderer::Renderer as _;
            let mut messages = vec![];
            let mut shell = Shell::new(&mut messages);
            let view = Rectangle::with_size(size);
            el.as_widget_mut().update(
                tree,
                &Event::Window(window::Event::RedrawRequested(at)),
                Layout::new(&node),
                mouse::Cursor::Unavailable,
                renderer,
                &mut Null,
                &mut shell,
                &view,
            );
            assert!(!shell.is_event_captured());
            let redraw = shell.redraw_request();
            assert!(messages.is_empty());
            assert_eq!(
                el.as_widget_mut().layout(tree, renderer, &limits).size(),
                size
            );
            renderer.reset(iced::Rectangle::with_size(size));
            el.as_widget().draw(
                tree,
                renderer,
                &iced::Theme::Dark,
                &renderer::Style::default(),
                Layout::new(&node),
                mouse::Cursor::Unavailable,
                &view,
            );
            let pixels = renderer.screenshot(Size::new(64, 48), 1.0, Color::WHITE);
            (redraw, pixels[(24 * 64 + 32) * 4])
        };
        use window::RedrawRequest::{NextFrame, Wait};
        let (request, first) = sample(&mut el, &mut tree, &mut renderer, start);
        assert_eq!(request, NextFrame);
        let (request, middle) = sample(&mut el, &mut tree, &mut renderer, start + SHEET_ENTER / 3);
        assert_eq!(request, NextFrame);
        let (request, end) = sample(&mut el, &mut tree, &mut renderer, start + SHEET_ENTER);
        assert_eq!(request, Wait);
        assert!(
            first > middle && middle > end,
            "white behind the sheet: {first}, {middle}, {end}"
        );
        assert_eq!(
            sample(&mut el, &mut tree, &mut renderer, start + SHEET_ENTER * 2),
            (Wait, end)
        );

        // A mounted reduced-motion sheet has the same final pixels on the very first frame.
        let mut instant = modal_scrim::<()>(base, true);
        let mut instant_tree = Tree::new(&instant);
        assert_eq!(
            sample(&mut instant, &mut instant_tree, &mut renderer, start),
            (Wait, end)
        );
        // A live change while open also snaps without re-running on later theme changes.
        let mut interrupted_tree = Tree::new(&el);
        instant.as_widget().diff(&mut interrupted_tree);
        el.as_widget().diff(&mut interrupted_tree);
        assert_eq!(
            sample(&mut el, &mut interrupted_tree, &mut renderer, start),
            (Wait, end)
        );
    }
}
