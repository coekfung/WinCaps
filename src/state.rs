//! Gesture decisions use event timestamps, not timer delivery order.

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    CtrlSpace,
    Caps(bool),
}

pub struct Press {
    started: u32,
    caps: bool,
    handled: bool,
    hold_ms: u32,
}

impl Press {
    pub fn new(started: u32, caps: bool, hold_ms: u32) -> Self {
        Self {
            started,
            caps,
            handled: false,
            hold_ms,
        }
    }
    pub fn cancel(&mut self) {
        self.handled = true;
    }

    pub fn finished(&self) -> bool {
        self.handled
    }

    pub fn hold(&mut self, now: u32) -> Option<Action> {
        if self.handled || now.wrapping_sub(self.started) < self.hold_ms {
            return None;
        }
        self.handled = true;
        Some(Action::Caps(!self.caps))
    }

    pub fn release(mut self, now: u32) -> Option<Action> {
        if self.handled {
            None
        } else if now.wrapping_sub(self.started) >= self.hold_ms {
            self.hold(now)
        } else if self.caps {
            Some(Action::Caps(false))
        } else {
            Some(Action::CtrlSpace)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tap_and_hold_contract() {
        for threshold in crate::settings::HOLD_PRESETS {
            assert_eq!(
                Press::new(0, false, threshold).release(threshold - 1),
                Some(Action::CtrlSpace)
            );
            assert_eq!(
                Press::new(0, false, threshold).release(threshold),
                Some(Action::Caps(true))
            );
        }
        assert_eq!(
            Press::new(0, false, 350).release(349),
            Some(Action::CtrlSpace)
        );
        assert_eq!(
            Press::new(0, true, 350).release(349),
            Some(Action::Caps(false))
        );
        assert_eq!(
            Press::new(0, false, 350).release(350),
            Some(Action::Caps(true))
        );
        assert_eq!(
            Press::new(0, true, 350).release(350),
            Some(Action::Caps(false))
        );
        for caps in [false, true] {
            let mut press = Press::new(0, caps, 350);
            assert_eq!(press.hold(349), None);
            assert_eq!(press.hold(350), Some(Action::Caps(!caps)));
            assert_eq!(press.hold(700), None);
            assert_eq!(press.release(701), None);
        }
    }

    #[test]
    fn cancellation_and_clock_wrap() {
        let mut press = Press::new(0, false, 350);
        press.cancel();
        assert_eq!(press.hold(350), None);
        assert_eq!(press.release(351), None);
        assert_eq!(
            Press::new(u32::MAX - 100, false, 350).release(249),
            Some(Action::Caps(true))
        );
    }
}
