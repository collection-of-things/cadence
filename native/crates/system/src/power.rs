use cadence_protocol::PlaybackStatus;

/// What the playback controller should do for a power or playback-state transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuspendAction {
    Pause,
    Resume,
    Nothing,
}

/// Pure sleep/resume decision logic. The events themselves come from Rune's `App::on_power`, which
/// covers macOS, Windows and Linux.
///
/// Electron's `suspendPaused` flag: only a pause that sleep caused is resumed. Unlike Electron,
/// playing again before the wake drops the pending resume.
#[derive(Clone, Copy, Debug, Default)]
pub struct SuspendPolicy {
    sleep_paused: bool,
}

impl SuspendPolicy {
    pub fn new() -> Self {
        Self::default()
    }

    /// The machine is going to sleep. Returns [`SuspendAction::Pause`] only for a currently
    /// playing session.
    pub fn on_suspend(&mut self, status: PlaybackStatus) -> SuspendAction {
        // A Mac can wake in the dark and sleep again with nobody there to resume for. That second
        // suspend finds playback paused and must keep the resume the first one owes.
        if status != PlaybackStatus::Playing {
            return SuspendAction::Nothing;
        }
        self.sleep_paused = true;
        SuspendAction::Pause
    }

    /// The machine woke up. Resume exactly once, only if suspend itself caused the pause.
    pub fn on_resume(&mut self) -> SuspendAction {
        if std::mem::take(&mut self.sleep_paused) { SuspendAction::Resume } else { SuspendAction::Nothing }
    }

    /// Playback status changed for any other reason. Explicitly playing again cancels the pending
    /// resume; pausing while asleep preserves it. Pauses while awake mean the suspend marker was
    /// already consumed and are no-ops.
    pub fn on_status_change(&mut self, status: PlaybackStatus) {
        if status == PlaybackStatus::Playing {
            self.sleep_paused = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playing_suspend_pauses_and_wake_resumes_once() {
        let mut policy = SuspendPolicy::new();
        assert_eq!(policy.on_suspend(PlaybackStatus::Playing), SuspendAction::Pause);
        assert_eq!(policy.on_resume(), SuspendAction::Resume);
        assert_eq!(policy.on_resume(), SuspendAction::Nothing);
    }

    #[test]
    fn paused_or_stopped_suspend_does_not_resume() {
        for status in [PlaybackStatus::Paused, PlaybackStatus::Stopped, PlaybackStatus::Loading, PlaybackStatus::Buffering] {
            let mut policy = SuspendPolicy::new();
            assert_eq!(policy.on_suspend(status), SuspendAction::Nothing);
            assert_eq!(policy.on_resume(), SuspendAction::Nothing);
        }
    }

    #[test]
    fn a_second_suspend_keeps_the_resume_owed_by_the_first() {
        let mut policy = SuspendPolicy::new();
        assert_eq!(policy.on_suspend(PlaybackStatus::Playing), SuspendAction::Pause);
        policy.on_status_change(PlaybackStatus::Paused);
        assert_eq!(policy.on_suspend(PlaybackStatus::Paused), SuspendAction::Nothing);
        assert_eq!(policy.on_resume(), SuspendAction::Resume);
    }

    #[test]
    fn playing_again_before_wake_cancels_resume() {
        let mut policy = SuspendPolicy::new();
        assert_eq!(policy.on_suspend(PlaybackStatus::Playing), SuspendAction::Pause);
        policy.on_status_change(PlaybackStatus::Playing);
        assert_eq!(policy.on_resume(), SuspendAction::Nothing);
    }

    #[test]
    fn staying_paused_preserves_resume() {
        let mut policy = SuspendPolicy::new();
        assert_eq!(policy.on_suspend(PlaybackStatus::Playing), SuspendAction::Pause);
        policy.on_status_change(PlaybackStatus::Paused);
        assert_eq!(policy.on_resume(), SuspendAction::Resume);
    }
}
