//! Lifetime of one transient HUD message (a toast or a session notice).
//!
//! The state machine never reads the clock and never depends on animation frames: the caller
//! passes `now`, schedules the delays it is handed as plain timer tasks, and discards any timer
//! whose `epoch` is no longer current. A fade therefore finishes even in a minimized, occluded
//! or unfocused window where no frame arrives. Frames only smooth the alpha between those timers.

use iced::time::{Duration, Instant};

use crate::widgets::motion;

/// How long an informational message stays fully visible before it fades.
pub(crate) const INFO_VISIBLE: Duration = Duration::from_millis(3500);
/// Warnings and errors stay longer; the owning view keeps any actionable error state.
pub(crate) const ALERT_VISIBLE: Duration = Duration::from_secs(7);
/// Slide-up and fade-in.
pub(crate) const ENTER: Duration = motion::MEDIUM;
/// Fade-out, shorter than the entrance.
/// `motion::exit_of(motion::MEDIUM)`; a test keeps the two equal.
pub(crate) const EXIT: Duration = Duration::from_millis(150);
/// How far the pill travels while entering, in logical pixels.
pub(crate) const RISE: f32 = 12.0;

/// Which message a timer belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HudSource {
    Toast,
    Notice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HudPhase {
    /// The visible period ended.
    Expire,
    /// The fade-out ended.
    Remove,
}

/// Identifies one scheduled timer. A timer that no longer matches is stale and ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HudTicket {
    pub source: HudSource,
    pub id: u64,
    pub epoch: u32,
    pub phase: HudPhase,
}

/// What the owner must do after an expiry timer fires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Expiry {
    /// Stale, held by the pointer or keyboard, or already fading.
    Ignore,
    /// Remove the message now (Reduce Motion).
    Remove,
    /// A fade started; schedule `HudPhase::Remove` after the given delay.
    Fade(Duration),
}

#[derive(Debug, Clone)]
pub(crate) struct HudLife {
    pub id: u64,
    pub epoch: u32,
    visible_for: Duration,
    consumed: Duration,
    running_since: Instant,
    entered_at: Instant,
    fade_started: Option<Instant>,
    hover: bool,
    focus: bool,
    suspended_hold: bool,
    reduce_motion: bool,
}

impl HudLife {
    pub(crate) fn new(id: u64, visible_for: Duration, now: Instant, reduce_motion: bool) -> Self {
        Self {
            id,
            epoch: 0,
            visible_for,
            consumed: Duration::ZERO,
            running_since: now,
            entered_at: now,
            fade_started: None,
            hover: false,
            focus: false,
            suspended_hold: false,
            reduce_motion,
        }
    }

    pub(crate) fn ticket(&self, source: HudSource, phase: HudPhase) -> HudTicket {
        HudTicket {
            source,
            id: self.id,
            epoch: self.epoch,
            phase,
        }
    }

    /// Delay before the first expiry timer.
    pub(crate) fn initial_delay(&self) -> Duration {
        self.visible_for
    }

    pub(crate) fn is_held(&self) -> bool {
        self.hover || self.focus
    }

    pub(crate) fn is_fading(&self) -> bool {
        self.fade_started.is_some()
    }

    pub(crate) fn set_reduce_motion(&mut self, reduce: bool) {
        self.reduce_motion = reduce;
    }

    pub(crate) fn set_hover(&mut self, hover: bool, now: Instant) -> Option<Duration> {
        let before = self.is_held();
        self.hover = hover;
        self.after_hold_change(before, now)
    }

    pub(crate) fn set_focus(&mut self, focus: bool, now: Instant) -> Option<Duration> {
        let before = self.is_held();
        self.focus = focus;
        self.after_hold_change(before, now)
    }

    /// Drops holds from the old widget tree and resumes their lifetime once it is mounted again.
    pub(crate) fn set_mounted(&mut self, mounted: bool, now: Instant) -> Option<Duration> {
        if !mounted && self.is_held() {
            self.hover = false;
            self.focus = false;
            self.suspended_hold = true;
        } else if mounted && self.suspended_hold {
            self.suspended_hold = false;
            return self.after_hold_change(true, now);
        }
        None
    }

    /// Returns the delay of a new expiry timer when the hold ended.
    fn after_hold_change(&mut self, before: bool, now: Instant) -> Option<Duration> {
        let held = self.is_held();
        if held == before {
            return None;
        }
        // Any scheduled timer belongs to the old state.
        self.epoch = self.epoch.wrapping_add(1);
        if held {
            self.consumed += now.saturating_duration_since(self.running_since);
            // Reaching for a fading message brings it back at full strength.
            self.fade_started = None;
            None
        } else {
            self.running_since = now;
            Some(self.visible_for.saturating_sub(self.consumed))
        }
    }

    /// Handles the expiry timer.
    pub(crate) fn expire(&mut self, epoch: u32, now: Instant) -> Expiry {
        if epoch != self.epoch || self.is_held() || self.suspended_hold || self.is_fading() {
            return Expiry::Ignore;
        }
        if self.reduce_motion {
            return Expiry::Remove;
        }
        self.fade_started = Some(now);
        self.epoch = self.epoch.wrapping_add(1);
        Expiry::Fade(EXIT)
    }

    /// True when the removal timer is current and the message should now be dropped.
    pub(crate) fn should_remove(&self, epoch: u32) -> bool {
        epoch == self.epoch && self.is_fading() && !self.is_held()
    }

    /// Opacity: ramps in over `ENTER`, holds at 1.0, ramps out over `EXIT`.
    pub(crate) fn alpha(&self, now: Instant) -> f32 {
        if let Some(start) = self.fade_started {
            let t = now.saturating_duration_since(start).as_secs_f32() / EXIT.as_secs_f32();
            return 1.0 - motion::ease_in(t);
        }
        self.enter_progress(now)
    }

    /// Upward offset left to travel, in pixels: `RISE` at the start of the entrance, then 0.
    pub(crate) fn rise(&self, now: Instant) -> f32 {
        RISE * (1.0 - self.enter_progress(now))
    }

    fn enter_progress(&self, now: Instant) -> f32 {
        if self.reduce_motion {
            return 1.0;
        }
        let t = now.saturating_duration_since(self.entered_at).as_secs_f32() / ENTER.as_secs_f32();
        motion::ease_out(t)
    }

    /// Whether the picture still changes with time and needs another frame.
    pub(crate) fn wants_frames(&self, now: Instant) -> bool {
        if self.reduce_motion {
            return false;
        }
        match self.fade_started {
            Some(start) => now.saturating_duration_since(start) < EXIT,
            None => now.saturating_duration_since(self.entered_at) < ENTER,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn life(now: Instant) -> HudLife {
        HudLife::new(1, INFO_VISIBLE, now, false)
    }

    #[test]
    fn exit_is_the_shared_shorter_exit_of_the_enter() {
        let shared = motion::exit_of(ENTER).as_secs_f32();
        assert!((EXIT.as_secs_f32() - shared).abs() < 0.001);
        assert!(EXIT < ENTER);
    }

    #[test]
    fn expiry_fades_then_removal_needs_no_frames() {
        let t0 = Instant::now();
        let mut hud = life(t0);
        let epoch = hud.epoch;
        assert_eq!(hud.expire(epoch, t0 + INFO_VISIBLE), Expiry::Fade(EXIT));
        assert!(hud.is_fading());
        // The removal timer alone ends the message: no animation tick was ever delivered.
        assert!(hud.should_remove(hud.epoch));
        assert!(!hud.should_remove(epoch), "the expiry ticket is stale now");
        assert_eq!(hud.alpha(t0 + INFO_VISIBLE + EXIT * 4), 0.0);
    }

    #[test]
    fn stale_timers_are_ignored() {
        let t0 = Instant::now();
        let mut hud = life(t0);
        let old = hud.epoch;
        let _ = hud.set_hover(true, t0);
        let _ = hud.set_hover(false, t0);
        assert_eq!(hud.expire(old, t0 + INFO_VISIBLE), Expiry::Ignore);
        assert!(!hud.is_fading());
        assert!(!hud.should_remove(old));
    }

    #[test]
    fn hover_and_focus_pause_expiry_and_leave_resumes_with_the_remainder() {
        let t0 = Instant::now();
        let mut hud = life(t0);
        let one_second = Duration::from_secs(1);
        assert_eq!(hud.set_hover(true, t0 + one_second), None);
        assert!(hud.is_held());
        // Still held when a timer fires: nothing happens.
        assert_eq!(hud.expire(hud.epoch, t0 + INFO_VISIBLE), Expiry::Ignore);
        // Keyboard focus keeps the hold even after the pointer leaves.
        assert_eq!(hud.set_focus(true, t0 + one_second * 5), None);
        assert_eq!(hud.set_hover(false, t0 + one_second * 6), None);
        assert!(hud.is_held());
        let remaining = hud
            .set_focus(false, t0 + one_second * 9)
            .expect("leaving resumes the timer");
        assert_eq!(remaining, INFO_VISIBLE - one_second);
        assert_eq!(hud.expire(hud.epoch, t0), Expiry::Fade(EXIT));
    }

    #[test]
    fn hovering_a_fading_message_brings_it_back() {
        let t0 = Instant::now();
        let mut hud = life(t0);
        let epoch = hud.epoch;
        let _ = hud.expire(epoch, t0);
        let fade_epoch = hud.epoch;
        let _ = hud.set_hover(true, t0 + EXIT / 2);
        assert!(!hud.is_fading());
        assert!(!hud.should_remove(fade_epoch));
        assert_eq!(hud.alpha(t0 + ENTER * 2), 1.0);
    }

    #[test]
    fn reduce_motion_removes_instantly_and_never_wants_frames() {
        let t0 = Instant::now();
        let mut hud = HudLife::new(2, ALERT_VISIBLE, t0, true);
        assert!(!hud.wants_frames(t0));
        assert_eq!(hud.alpha(t0), 1.0);
        assert_eq!(hud.rise(t0), 0.0);
        assert_eq!(hud.expire(hud.epoch, t0 + ALERT_VISIBLE), Expiry::Remove);
    }

    #[test]
    fn entrance_rises_and_fades_in_then_goes_idle() {
        let t0 = Instant::now();
        let hud = life(t0);
        assert_eq!(hud.alpha(t0), 0.0);
        assert_eq!(hud.rise(t0), RISE);
        assert!(hud.wants_frames(t0));
        assert!(hud.alpha(t0 + ENTER / 2) > 0.5);
        assert_eq!(hud.alpha(t0 + ENTER), 1.0);
        assert_eq!(hud.rise(t0 + ENTER), 0.0);
        assert!(!hud.wants_frames(t0 + ENTER));
    }
}
