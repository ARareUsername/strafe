//! Pure-Rust, Win32-independent SOCD state machine & Smart Typing Guard.

use crate::config::{KeyMapping, Profile, SmartTypingConfig, SocdMode};
use crate::scancode::{is_letter_or_punct, is_right_hand_key};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SynthEvents {
    buf: [(u16, bool); 4],
    len: u8,
}

impl Default for SynthEvents {
    fn default() -> Self {
        Self::new()
    }
}

impl SynthEvents {
    pub const fn new() -> Self {
        Self {
            buf: [(0, false); 4],
            len: 0,
        }
    }

    pub const fn single(sc: u16, is_down: bool) -> Self {
        Self {
            buf: [(sc, is_down), (0, false), (0, false), (0, false)],
            len: 1,
        }
    }

    #[inline]
    pub fn push(&mut self, ev: (u16, bool)) {
        let i = self.len as usize;
        if i < self.buf.len() {
            self.buf[i] = ev;
            self.len += 1;
        }
    }

    #[inline]
    pub fn as_slice(&self) -> &[(u16, bool)] {
        &self.buf[..self.len as usize]
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyDecision {
    pub suppress_original: bool,
    /// `(scancode, is_down)` synthetic events to emit via `SendInput`.
    pub synthetic_events: SynthEvents,
}

impl KeyDecision {
    #[inline]
    fn pass() -> Self {
        Self {
            suppress_original: false,
            synthetic_events: SynthEvents::new(),
        }
    }

    #[inline]
    fn suppress() -> Self {
        Self {
            suppress_original: true,
            synthetic_events: SynthEvents::new(),
        }
    }
}

#[derive(Debug, Clone)]
struct PairState {
    mapping: KeyMapping,
    phys_a: bool,
    phys_b: bool,
    out_a: bool,
    out_b: bool,
    /// For `FirstWin`: which key claimed priority first (`Some(true)` = A, `Some(false)` = B).
    first_owner: Option<bool>,
    /// For `OppositeNoRepress`: suppressed until physically released and pressed again.
    blocked_a: bool,
    blocked_b: bool,
}

impl PairState {
    fn new(mapping: KeyMapping) -> Self {
        Self {
            mapping,
            phys_a: false,
            phys_b: false,
            out_a: false,
            out_b: false,
            first_owner: None,
            blocked_a: false,
            blocked_b: false,
        }
    }

    fn clear_without_repress(&mut self) {
        self.phys_a = false;
        self.phys_b = false;
        self.out_a = false;
        self.out_b = false;
        self.first_owner = None;
        self.blocked_a = false;
        self.blocked_b = false;
    }

    fn release_active(&mut self, out: &mut Vec<(u16, bool)>) {
        if self.out_a {
            let key = if self.mapping.mode == SocdMode::Remap {
                self.mapping.key_b
            } else {
                self.mapping.key_a
            };
            out.push((key, false));
        }
        if self.out_b {
            out.push((self.mapping.key_b, false));
        }
        self.clear_without_repress();
    }
}

pub struct SocdEngine {
    enabled: bool,
    smart_typing: SmartTypingConfig,
    pairs: Vec<PairState>,
    typing_mode: bool,
    last_typing_at: Option<Instant>,
    last_non_socd_letter_at: Option<Instant>,
    socd_hold_start: Option<(u16, Instant)>,
}

impl Default for SocdEngine {
    fn default() -> Self {
        Self::new(&Profile::default_global())
    }
}

impl SocdEngine {
    pub fn new(profile: &Profile) -> Self {
        Self {
            enabled: profile.enabled,
            smart_typing: profile.smart_typing.clone(),
            pairs: profile.mappings.iter().cloned().map(PairState::new).collect(),
            typing_mode: false,
            last_typing_at: None,
            last_non_socd_letter_at: None,
            socd_hold_start: None,
        }
    }

    pub fn set_profile(&mut self, profile: &Profile) -> Vec<(u16, bool)> {
        let released = self.release_all();
        self.enabled = profile.enabled;
        self.smart_typing = profile.smart_typing.clone();
        self.pairs = profile.mappings.iter().cloned().map(PairState::new).collect();
        self.typing_mode = false;
        self.last_typing_at = None;
        self.last_non_socd_letter_at = None;
        self.socd_hold_start = None;
        released
    }

    pub fn is_typing_mode(&self) -> bool {
        self.typing_mode
    }

    pub fn release_all(&mut self) -> Vec<(u16, bool)> {
        let mut out = Vec::new();
        for pair in &mut self.pairs {
            pair.release_active(&mut out);
        }
        self.typing_mode = false;
        self.socd_hold_start = None;
        out
    }

    fn is_socd_key(&self, sc: u16) -> bool {
        self.pairs.iter().any(|p| {
            if p.mapping.mode == SocdMode::Remap {
                p.mapping.key_a == sc
            } else {
                p.mapping.key_a == sc || p.mapping.key_b == sc
            }
        })
    }

    fn enter_typing_mode(&mut self, now: Instant) {
        if !self.typing_mode {
            self.typing_mode = true;
            // Clear pair state WITHOUT synthetic re-presses so overlapping letters never double.
            for pair in &mut self.pairs {
                pair.clear_without_repress();
            }
            self.socd_hold_start = None;
        }
        self.last_typing_at = Some(now);
    }

    fn update_typing_guard(&mut self, sc: u16, is_down: bool, now: Instant) -> bool {
        if !self.smart_typing.enabled {
            return false;
        }

        let is_socd = self.is_socd_key(sc);

        if self.typing_mode {
            // 1. Explicit chat close keys (Enter, Esc)
            if is_down && self.smart_typing.chat_close_scancodes.contains(&sc) {
                self.typing_mode = false;
                self.socd_hold_start = None;
                self.last_non_socd_letter_at = None;
                return true;
            }

            // 2. Typing activity refreshes idle timer
            if is_down && is_letter_or_punct(sc) && !is_socd {
                self.last_typing_at = Some(now);
                self.socd_hold_start = None;
                return true;
            }

            // 3. SOCD key while in typing mode: resume on idle timeout or sustained hold
            if is_socd {
                if is_down {
                    if let Some(last) = self.last_typing_at {
                        if now.duration_since(last)
                            >= Duration::from_millis(self.smart_typing.idle_resume_ms)
                        {
                            self.typing_mode = false;
                            self.socd_hold_start = None;
                            return false;
                        }
                    }
                    match self.socd_hold_start {
                        Some((held_sc, started)) if held_sc == sc => {
                            if now.duration_since(started)
                                >= Duration::from_millis(self.smart_typing.hold_resume_ms)
                            {
                                self.typing_mode = false;
                                self.socd_hold_start = None;
                                return false;
                            }
                        }
                        _ => {
                            self.socd_hold_start = Some((sc, now));
                        }
                    }
                } else if self.socd_hold_start.map(|(k, _)| k) == Some(sc) {
                    self.socd_hold_start = None;
                }
            }

            return true;
        }

        // Not in typing mode: check triggers only on key down.
        if is_down && !is_socd {
            if self.smart_typing.chat_open_scancodes.contains(&sc) {
                self.enter_typing_mode(now);
                return true;
            }
            if self.smart_typing.right_hand_trigger && is_right_hand_key(sc) {
                self.enter_typing_mode(now);
                return true;
            }
            if is_letter_or_punct(sc) {
                if let Some(prev) = self.last_non_socd_letter_at {
                    if now.duration_since(prev) <= Duration::from_millis(450) {
                        self.enter_typing_mode(now);
                        return true;
                    }
                }
                self.last_non_socd_letter_at = Some(now);
            }
        }

        false
    }

    pub fn process_key(&mut self, sc: u16, is_down: bool, now: Instant) -> KeyDecision {
        if !self.enabled {
            return KeyDecision::pass();
        }

        if self.update_typing_guard(sc, is_down, now) {
            return KeyDecision::pass();
        }

        let Some(pair) = self.pairs.iter_mut().find(|p| {
            if p.mapping.mode == SocdMode::Remap {
                p.mapping.key_a == sc
            } else {
                p.mapping.key_a == sc || p.mapping.key_b == sc
            }
        }) else {
            return KeyDecision::pass();
        };

        let is_a = sc == pair.mapping.key_a;
        let key_a = pair.mapping.key_a;
        let key_b = pair.mapping.key_b;

        match pair.mapping.mode {
            SocdMode::Remap => {
                pair.phys_a = is_down;
                pair.out_a = is_down;
                KeyDecision {
                    suppress_original: true,
                    synthetic_events: SynthEvents::single(key_b, is_down),
                }
            }

            SocdMode::Opposite => {
                let mut decision = KeyDecision::pass();
                if is_a {
                    pair.phys_a = is_down;
                    if is_down {
                        if pair.out_b {
                            pair.out_b = false;
                            decision.synthetic_events.push((key_b, false));
                        }
                        pair.out_a = true;
                    } else {
                        pair.out_a = false;
                        if pair.phys_b && !pair.out_b {
                            pair.out_b = true;
                            decision.synthetic_events.push((key_b, true));
                        }
                    }
                } else {
                    pair.phys_b = is_down;
                    if is_down {
                        if pair.out_a {
                            pair.out_a = false;
                            decision.synthetic_events.push((key_a, false));
                        }
                        pair.out_b = true;
                    } else {
                        pair.out_b = false;
                        if pair.phys_a && !pair.out_a {
                            pair.out_a = true;
                            decision.synthetic_events.push((key_a, true));
                        }
                    }
                }
                decision
            }

            SocdMode::OppositeNoRepress => {
                let mut decision = KeyDecision::pass();
                if is_a {
                    pair.phys_a = is_down;
                    if is_down {
                        pair.blocked_a = false;
                        if pair.out_b {
                            pair.out_b = false;
                            pair.blocked_b = true;
                            decision.synthetic_events.push((key_b, false));
                        }
                        pair.out_a = true;
                    } else {
                        pair.out_a = false;
                        pair.blocked_a = false;
                        // Intentionally do NOT re-press B even if phys_b is still true.
                    }
                } else {
                    pair.phys_b = is_down;
                    if is_down {
                        pair.blocked_b = false;
                        if pair.out_a {
                            pair.out_a = false;
                            pair.blocked_a = true;
                            decision.synthetic_events.push((key_a, false));
                        }
                        pair.out_b = true;
                    } else {
                        pair.out_b = false;
                        pair.blocked_b = false;
                    }
                }
                decision
            }

            SocdMode::Neutral => {
                let mut decision = KeyDecision::pass();
                if is_a {
                    pair.phys_a = is_down;
                    if is_down {
                        if pair.phys_b {
                            if pair.out_b {
                                pair.out_b = false;
                                decision.synthetic_events.push((key_b, false));
                            }
                            pair.out_a = false;
                            decision.suppress_original = true;
                        } else {
                            pair.out_a = true;
                        }
                    } else {
                        pair.out_a = false;
                        if pair.phys_b && !pair.out_b {
                            pair.out_b = true;
                            decision.synthetic_events.push((key_b, true));
                        }
                    }
                } else {
                    pair.phys_b = is_down;
                    if is_down {
                        if pair.phys_a {
                            if pair.out_a {
                                pair.out_a = false;
                                decision.synthetic_events.push((key_a, false));
                            }
                            pair.out_b = false;
                            decision.suppress_original = true;
                        } else {
                            pair.out_b = true;
                        }
                    } else {
                        pair.out_b = false;
                        if pair.phys_a && !pair.out_a {
                            pair.out_a = true;
                            decision.synthetic_events.push((key_a, true));
                        }
                    }
                }
                decision
            }

            SocdMode::FirstWin => {
                if is_a {
                    pair.phys_a = is_down;
                    if is_down {
                        if pair.first_owner == Some(false) {
                            KeyDecision::suppress()
                        } else {
                            pair.first_owner = Some(true);
                            pair.out_a = true;
                            KeyDecision::pass()
                        }
                    } else {
                        pair.out_a = false;
                        if pair.first_owner == Some(true) {
                            if pair.phys_b {
                                pair.first_owner = Some(false);
                                pair.out_b = true;
                                return KeyDecision {
                                    suppress_original: false,
                                    synthetic_events: SynthEvents::single(key_b, true),
                                };
                            } else {
                                pair.first_owner = None;
                            }
                        }
                        KeyDecision::pass()
                    }
                } else {
                    pair.phys_b = is_down;
                    if is_down {
                        if pair.first_owner == Some(true) {
                            KeyDecision::suppress()
                        } else {
                            pair.first_owner = Some(false);
                            pair.out_b = true;
                            KeyDecision::pass()
                        }
                    } else {
                        pair.out_b = false;
                        if pair.first_owner == Some(false) {
                            if pair.phys_a {
                                pair.first_owner = Some(true);
                                pair.out_a = true;
                                return KeyDecision {
                                    suppress_original: false,
                                    synthetic_events: SynthEvents::single(key_a, true),
                                };
                            } else {
                                pair.first_owner = None;
                            }
                        }
                        KeyDecision::pass()
                    }
                }
            }

            SocdMode::PriorityA => {
                if is_a {
                    pair.phys_a = is_down;
                    if is_down {
                        let mut d = KeyDecision::pass();
                        if pair.out_b {
                            pair.out_b = false;
                            d.synthetic_events.push((key_b, false));
                        }
                        pair.out_a = true;
                        d
                    } else {
                        pair.out_a = false;
                        let mut d = KeyDecision::pass();
                        if pair.phys_b && !pair.out_b {
                            pair.out_b = true;
                            d.synthetic_events.push((key_b, true));
                        }
                        d
                    }
                } else {
                    pair.phys_b = is_down;
                    if is_down {
                        if pair.phys_a {
                            KeyDecision::suppress()
                        } else {
                            pair.out_b = true;
                            KeyDecision::pass()
                        }
                    } else {
                        pair.out_b = false;
                        KeyDecision::pass()
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scancode::{SC_A, SC_BACKSPACE, SC_D, SC_ENTER, SC_ESC, SC_S, SC_W};

    fn make_engine(mode: SocdMode, smart_typing: bool) -> SocdEngine {
        let mut p = Profile::default_global();
        p.smart_typing.enabled = smart_typing;
        p.mappings = vec![
            KeyMapping {
                mode,
                key_a: SC_W,
                key_b: SC_S,
            },
            KeyMapping {
                mode,
                key_a: SC_A,
                key_b: SC_D,
            },
        ];
        SocdEngine::new(&p)
    }

    #[test]
    fn opposite_last_win_and_repress() {
        let t = Instant::now();
        let mut e = make_engine(SocdMode::Opposite, false);
        assert_eq!(e.process_key(SC_A, true, t), KeyDecision::pass());
        let d2 = e.process_key(SC_D, true, t);
        assert!(!d2.suppress_original);
        assert_eq!(d2.synthetic_events.as_slice(), &[(SC_A, false)]);
        let d3 = e.process_key(SC_D, false, t);
        assert_eq!(d3.synthetic_events.as_slice(), &[(SC_A, true)]);
    }

    #[test]
    fn opposite_no_repress() {
        let t = Instant::now();
        let mut e = make_engine(SocdMode::OppositeNoRepress, false);
        e.process_key(SC_A, true, t);
        let d2 = e.process_key(SC_D, true, t);
        assert_eq!(d2.synthetic_events.as_slice(), &[(SC_A, false)]);
        let d3 = e.process_key(SC_D, false, t);
        assert!(d3.synthetic_events.is_empty());
    }

    #[test]
    fn neutral_cancels_and_restores() {
        let t = Instant::now();
        let mut e = make_engine(SocdMode::Neutral, false);
        e.process_key(SC_A, true, t);
        let d2 = e.process_key(SC_D, true, t);
        assert!(d2.suppress_original);
        assert_eq!(d2.synthetic_events.as_slice(), &[(SC_A, false)]);
        let d3 = e.process_key(SC_D, false, t);
        assert_eq!(d3.synthetic_events.as_slice(), &[(SC_A, true)]);
    }

    #[test]
    fn first_win_holds_first_key() {
        let t = Instant::now();
        let mut e = make_engine(SocdMode::FirstWin, false);
        e.process_key(SC_A, true, t);
        let d2 = e.process_key(SC_D, true, t);
        assert!(d2.suppress_original);
        let d3 = e.process_key(SC_A, false, t);
        assert_eq!(d3.synthetic_events.as_slice(), &[(SC_D, true)]);
    }

    #[test]
    fn priority_a_always_wins() {
        let t = Instant::now();
        let mut e = make_engine(SocdMode::PriorityA, false);
        e.process_key(SC_D, true, t);
        let d2 = e.process_key(SC_A, true, t);
        assert_eq!(d2.synthetic_events.as_slice(), &[(SC_D, false)]);
        let d3 = e.process_key(SC_A, false, t);
        assert_eq!(d3.synthetic_events.as_slice(), &[(SC_D, true)]);
    }

    #[test]
    fn remap_translates_a_to_b() {
        let t = Instant::now();
        let mut e = make_engine(SocdMode::Remap, false);
        let d = e.process_key(SC_A, true, t);
        assert!(d.suppress_original);
        assert_eq!(d.synthetic_events.as_slice(), &[(SC_D, true)]);
    }

    #[test]
    fn smart_typing_prevents_double_letters_and_resumes() {
        let t = Instant::now();
        let mut e = make_engine(SocdMode::Opposite, true);

        // Enter typing mode via Backspace (or chat key).
        e.process_key(SC_BACKSPACE, true, t);
        assert!(e.is_typing_mode());

        // Overlapping "ad" -> release "d" must NOT emit synthetic A-down.
        e.process_key(SC_A, true, t + Duration::from_millis(10));
        e.process_key(SC_D, true, t + Duration::from_millis(20));
        let rel = e.process_key(SC_D, false, t + Duration::from_millis(30));
        assert!(rel.synthetic_events.is_empty());
        assert!(!rel.suppress_original);

        // Exit typing mode with Esc.
        e.process_key(SC_ESC, true, t + Duration::from_millis(50));
        assert!(!e.is_typing_mode());

        // SOCD works immediately again.
        e.process_key(SC_A, true, t + Duration::from_millis(60));
        let d = e.process_key(SC_D, true, t + Duration::from_millis(70));
        assert_eq!(d.synthetic_events.as_slice(), &[(SC_A, false)]);

        // Enter via Enter, resume via holding W >= 200ms.
        e.process_key(SC_ENTER, true, t + Duration::from_millis(100));
        assert!(e.is_typing_mode());
        e.process_key(SC_W, true, t + Duration::from_millis(150));
        assert!(e.is_typing_mode());
        e.process_key(SC_W, true, t + Duration::from_millis(360));
        assert!(!e.is_typing_mode());
    }
}
