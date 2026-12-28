impl Main {
    fn render_home(&self) -> Div {
        div()
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh(cx)))
            .on_action(cx.listener(|this, _: &page::Down, _, cx| this.down(cx)))
            .on_action(cx.listener(Self::copy_selection))
            .on_click(cx.listener(|this, _: &Click, _, cx| this.click(cx)))
    }

    fn render_row(&self) -> Div {
        div()
    }

    fn merge_modal(&self) -> Div {
        div()
    }

    fn set_pane(&mut self, pane: Pane) {
        self.pane = pane;
    }

    fn keep_asked(&mut self) {}

    fn open_link(&mut self, url: &str) {}
}

impl Settings {
    fn artifacts_pane(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        div()
    }
}

fn main() {}
