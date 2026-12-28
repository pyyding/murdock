use super::{AgentPrompt, Main, toasts::ToastAct};
use murdock_core::flow::{Next, Stopped};
use murdock_core::notice::Tone;

impl Main {
    pub(super) fn hand_off(&mut self, msg: String, stop: &Stopped) {
        let Next::Resolve { brief, .. } = &stop.next else { return self.fail(msg) };
        self.record(msg.clone().into(), true);
        if let Some(last) = self.history.activity.last_mut() {
            last.prompt = AgentPrompt::to_resolve(&stop.next);
        }
        self.toast_failure(Tone::Error, &msg, None, Some(ToastAct::CopyBrief(brief.clone())));
    }
}
