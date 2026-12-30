//! A pull request's page while it is read. What the list knows of it is drawn by the page's own code, and what it
//! does not has the room it took on the page read last in that repository, so little moves when the read lands.

use super::side::{Groups, LINE_H, side_group};
use crate::app::{Load, Main, tabs::DetailKey};
use crate::change::{Change, left_out};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{Div, div, px};
use murdock_core::forge::{Build, BuildState, PrState, rules::Standing};

/// How many lines the parts of a repository's page took that only a read brings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) struct Laid {
    pub(super) rules: usize,
    pub(super) builds: usize,
    pub(super) links: usize,
}

impl Default for Laid {
    /// Of a repository none was read of yet.
    fn default() -> Self {
        Self { rules: 1, builds: 1, links: 0 }
    }
}

/// The lines the builds take, those that passed folded into one, and the lines of links under them.
fn build_lines(builds: &[Build]) -> (usize, usize) {
    let passed = builds.iter().filter(|b| b.state == BuildState::Passed).count();
    let folded = left_out(0, passed);
    let shown = builds.iter().filter(|b| folded == 0 || b.state != BuildState::Passed);
    ((builds.len() - folded + usize::from(folded > 0)).max(1), shown.map(|b| b.links.len()).sum())
}

/// A part of the page that is not read yet: what it has to press works once it is, so nothing is pressed until then.
pub(super) fn still(part: Div) -> Div {
    div().relative().child(part).child(div().absolute().inset_0().block_mouse_except_scroll())
}

/// Lines not read yet, each as tall as the row that will take its place.
pub(super) fn bars(t: &Theme, lines: usize, site: &'static str) -> impl Iterator<Item = Div> {
    (0..lines).map(move |i| {
        let bar =
            crate::ui::skeleton_block_at(t, site).h(px(10.)).w(gpui::relative(0.5 + 0.1 * (i % 3) as f32));
        // grid: a row's line, with the air over and under it.
        div().h(px(LINE_H + 8.)).flex().items_center().child(bar)
    })
}

/// The tasks a pull request names, before they are read.
pub(super) fn tasks_coming(t: &Theme, named: usize) -> Div {
    // A task has its summary under it.
    let task = |bar: Div| div().h(px(2. * LINE_H + 8.)).child(bar);
    side_group(t, format!("Tasks · {named}")).children(bars(t, named, "change").map(task))
}

impl Main {
    /// Before every frame: the page being read as the list has it, and how the one that is read was laid out.
    pub(super) fn early_follows(&mut self) {
        self.early_reads();
        self.newer_follows();
    }

    fn early_reads(&mut self) {
        let Some(key @ DetailKey::Pr { repo, .. }) = self.reading.detail_key.clone() else {
            self.reading.early = None;
            return;
        };
        match self.reading.detail() {
            Some(Load::Loading) => {
                let known = self.loading_preview().and_then(|known| known.pr);
                let same = self.reading.early.as_ref().is_some_and(|(of, c)| *of == key && c.pr == known);
                if !same {
                    let session = self.repos.session(repo);
                    self.reading.early = known.map(|pr| {
                        let keys = session.map_or_else(Vec::new, |s| s.task_keys(&pr));
                        let mut c = Change::early(pr);
                        c.tasks.keys = keys;
                        (key, c)
                    });
                }
            }
            Some(Load::Ready(c))
                if !c.opening && c.pr.as_ref().is_some_and(|pr| pr.state == PrState::Open) =>
            {
                let was = self.reading.laid.get(&repo).copied().unwrap_or_default();
                let rules = self.rule_lines(c).unwrap_or(was.rules);
                let (builds, links) = build_lines(&c.builds);
                let laid = Laid { rules, builds, links };
                self.reading.laid.insert(repo, laid);
                self.reading.early = None;
            }
            _ => self.reading.early = None,
        }
    }

    /// How many lines the rules take, those met folded into one; `None` until the host has said them.
    fn rule_lines(&self, c: &Change) -> Option<usize> {
        let Some((rules, _)) = self.rules_known(c) else { return self.rules_answered().then_some(0) };
        let met = rules.checks.iter().filter(|c| c.standing == Standing::Met).count();
        Some(rules.checks.len() - met + usize::from(met > 0))
    }

    /// The page in front as the list has it, while it is read.
    pub(super) fn early(&self) -> Option<&Change> {
        let (of, c) = self.reading.early.as_ref()?;
        (self.reading.detail_key.as_ref() == Some(of)).then_some(c)
    }

    pub(super) fn laid(&self) -> Laid {
        let repo = self.reading.detail_repo();
        repo.and_then(|repo| self.reading.laid.get(&repo).copied()).unwrap_or_default()
    }

    /// The builds before they are read, with the room of those on the page read last.
    pub(super) fn builds_coming(&self, t: &Theme) -> Div {
        let laid = self.laid();
        let links = div().h(px(laid.links as f32 * LINE_H));
        side_group(t, "Builds").children(bars(t, laid.builds, "change")).child(links)
    }

    /// The groups that only the read brings. One that is not open may have no builds, and gets none.
    pub(super) fn groups_coming(&self, open: bool, t: &Theme) -> Groups {
        let named = self.early().map_or(0, |c| c.tasks.keys.len());
        let tasks = (named > 0).then(|| tasks_coming(t, named));
        let builds = open.then(|| self.builds_coming(t));
        let code = side_group(t, "Code").children(bars(t, 1, "change"));
        Groups { builds, tasks, code: Some(code), ..Groups::default() }
    }
}
