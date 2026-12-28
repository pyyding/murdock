use gpui::{Context, Div, div, prelude::*};
use murdock_core::remote::usage::MachineUsage;
use murdock_core::usage::{Runs, Stats};

use super::Section;
use super::Settings;
use super::requests::stat;
use crate::app::Main;
use crate::select;
use crate::settings::widgets::*;
use crate::theme::{Theme, mono};
use crate::typo::{Role, Typeset};
use crate::ui::*;

#[derive(Default)]
pub struct Usage {
    pub machines: Vec<MachineUsage>,
    pub syncing: bool,
    pub error: Option<String>,
}

impl Settings {
    pub(super) fn developer_pane(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let u = &self.usage;
        let mut pane = pane()
            .child(pane_header(t, Section::Developer.title(), Section::Developer.about()))
            .child(button_line(
                button("usage-sync", if u.syncing { "Refreshing…" } else { "Refresh usage" })
                    .icon(crate::icon::Icon::Refresh)
                    .small()
                    .disabled(u.syncing)
                    .on_click(cx.listener(|this, _, _, cx| this.with_settings(|s| s.sync_usage(cx)))),
            ));
        if let Some(e) = &u.error {
            pane = pane.child(banner(t, Tone::Danger, e.clone()));
        }
        if u.machines.is_empty() {
            return pane
                .child(note(t, if u.syncing { "Reading every machine…" } else { "Nothing read yet." }));
        }
        let mut total = Stats::default();
        for m in &u.machines {
            total.merge(&m.total());
        }
        if u.machines.len() > 1 {
            pane = pane.child(block(t, "All machines", String::new(), None, &total));
        }
        for m in &u.machines {
            let when = if m.here {
                "this machine".to_string()
            } else if m.read_at.is_empty() {
                "never read".to_string()
            } else {
                format!("read {}", crate::when::ago(&m.read_at))
            };
            let repos = format!(
                "{} · {} repositor{}",
                when,
                m.repos.len(),
                if m.repos.len() == 1 { "y" } else { "ies" }
            );
            pane = pane.child(block(t, &m.name, repos, m.error.as_deref(), &m.total()));
        }
        pane.child(flows(t, &u.machines))
    }
}

fn block(t: &Theme, name: &str, under: String, error: Option<&str>, s: &Stats) -> Div {
    let Runs { ended: flows, unfinished: failed } = s.flows_total();
    let mut b = div().flex().flex_col().gap_3().pt_4().child(group_label(t, name.to_string()));
    if !under.is_empty() {
        b = b.child(div().typeset(t, Role::MetaFaint).child(select::label(under)));
    }
    if let Some(e) = error {
        b = b.child(banner(t, Tone::Warning, format!("Not reached: {e}")));
    }
    b.child(
        div()
            .flex()
            .flex_wrap()
            .gap_6()
            .child(stat(t, "days used", s.days_used().to_string(), String::new(), t.text))
            .child(stat(
                t,
                "flows",
                flows.to_string(),
                format!("{failed} not to the end"),
                if failed > 0 { t.warning } else { t.text },
            ))
            .child(stat(
                t,
                "merged",
                s.pull_requests_merged.to_string(),
                format!("{} stacks", s.stacks_merged),
                t.text,
            )),
    )
}

fn flows(t: &Theme, machines: &[MachineUsage]) -> Div {
    let totals: Vec<Stats> = machines.iter().map(MachineUsage::total).collect();
    let mut names: Vec<&String> = totals.iter().flat_map(|s| s.flows.keys()).collect();
    names.sort();
    names.dedup();
    let cell = |text: String, faint: bool| {
        div()
            .w_24()
            .flex_none()
            .text_right()
            .font_family(mono())
            .typeset(t, if faint { Role::MetaFaint } else { Role::Meta })
            .child(select::read(text).cell())
    };
    let mut head = div().flex().items_center().gap_3().px_3().py_1().child(div().flex_1());
    for m in machines {
        head = head.child(cell(m.name.clone(), true));
    }
    let mut list = card().heading("Flows · runs (not to the end)").row(head);
    for name in names {
        let mut row = div().flex().items_center().gap_3().px_3().py_1().child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(mono())
                .typeset(t, Role::Small)
                .child(select::read(name.clone())),
        );
        for s in &totals {
            row = row.child(match s.flows.get(name) {
                Some(Runs { ended: n, unfinished: 0 }) => cell(n.to_string(), false),
                Some(Runs { ended: n, unfinished: f }) => {
                    cell(format!("{n} ({f})"), false).text_color(t.warning)
                }
                None => cell("–".into(), true),
            });
        }
        list = list.row(row);
    }
    div().pt_4().child(list.draw(t))
}
