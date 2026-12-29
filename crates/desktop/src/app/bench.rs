use super::{Load, Main, ops::StackOp, tabs::DetailKey};
use gpui::{Context, Window};
use std::time::{Duration, Instant};

const QUIET: Duration = Duration::from_millis(120);
const STEP_LIMIT: Duration = Duration::from_secs(60);
/// Steps with an argument that are done once the window has settled, as those without one are.
const SETTLES: [&str; 5] = ["pr", "artifact", "peek", "file", "theme"];

thread_local! {
    static HELD: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::ZERO) };
}

/// Notes the longest the window's thread went without answering, whatever it did: a frame, a key, a read that landed.
fn watch_held(cx: &mut gpui::App) {
    const EVERY: Duration = Duration::from_millis(4);
    cx.spawn(async move |cx| {
        loop {
            let at = Instant::now();
            cx.background_executor().timer(EVERY).await;
            HELD.set(HELD.get().max(at.elapsed().saturating_sub(EVERY)));
        }
    })
    .detach();
}

/// One step of two fingers on a trackpad in the middle of the window, sent as the system sends one.
fn fingers(touch_phase: gpui::TouchPhase, dx: f32, cx: &mut gpui::AsyncWindowContext) {
    cx.update(|window, cx| {
        let size = window.viewport_size();
        let ev = gpui::ScrollEvent {
            position: gpui::point(size.width * 0.5, size.height * 0.5),
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(dx), gpui::px(0.))),
            touch_phase,
            ..Default::default()
        };
        window.dispatch_event(gpui::PlatformInput::Scroll(ev), cx);
    })
    .ok();
}

impl Main {
    fn bench_settled(&self) -> bool {
        !self.ops.any()
            && self.home.boot.is_none()
            && !self.repos.iter().any(|r| r.read.reading())
            && !self.reading.detail.as_ref().is_some_and(|d| d.reading() || matches!(d.state, Load::Loading))
            && !self.cards.flow_card.as_ref().is_some_and(|c| c.planning())
            && !self.peeking.peek.get().is_some_and(crate::peek::Peek::searches)
    }

    pub(super) fn start_bench(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(steps) = std::env::var(format!("{}BENCH", murdock_core::brand::ENV_PREFIX)) else { return };
        let steps: Vec<String> =
            steps.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        watch_held(cx);
        cx.spawn_in(window, async move |this, cx| {
            let wait_settled = async |cx: &mut gpui::AsyncWindowContext| {
                let started = Instant::now();
                let mut quiet_since: Option<Instant> = None;
                loop {
                    cx.background_executor().timer(Duration::from_millis(20)).await;
                    let settled = this.update(cx, |this, _| this.bench_settled()).unwrap_or(true);
                    match (settled, quiet_since) {
                        (true, Some(t)) if t.elapsed() >= QUIET => return true,
                        (true, None) => quiet_since = Some(Instant::now()),
                        (false, _) => quiet_since = None,
                        _ => {}
                    }
                    if started.elapsed() > STEP_LIMIT {
                        return false;
                    }
                }
            };
            wait_settled(cx).await;
            for step in steps {
                let (h0, g0) = (murdock_core::trace::http_total(), murdock_core::trace::git_total());
                let at = Instant::now();
                HELD.set(Duration::ZERO);
                if let Some((kind, arg)) = step.split_once(':').filter(|(kind, _)| !SETTLES.contains(kind)) {
                    tracing::info!(target: "murdock::bench", step = %step, "step start");
                    crate::frames::mark(&step);
                    match kind {
                        "type" => {
                            for ch in arg.chars() {
                                let key = if ch == ' ' { "space".to_string() } else { ch.to_string() };
                                cx.update(|window, cx| {
                                    if let Ok(k) = gpui::Keystroke::parse_with_os(&key, crate::keys::host_os()) {
                                        window.dispatch_keystroke(k, cx);
                                    }
                                })
                                .ok();
                                cx.background_executor().timer(Duration::from_millis(80)).await;
                            }
                        }
                        // `key:ctrl-a`, and then the frame it asks for.
                        "key" => {
                            cx.update(|window, cx| {
                                if let Ok(k) = gpui::Keystroke::parse_with_os(arg, crate::keys::host_os()) {
                                    window.dispatch_keystroke(k, cx);
                                }
                            })
                            .ok();
                            cx.background_executor().timer(Duration::from_millis(400)).await;
                        }
                        // `press:3` clicks three times where the code is.
                        "press" => {
                            cx.update(|window, cx| {
                                let size = window.viewport_size();
                                let position = gpui::point(size.width * 0.6, size.height * 0.3);
                                let (button, modifiers) = (gpui::MouseButton::Left, Default::default());
                                for click_count in 1..=arg.parse().unwrap_or(1) {
                                    let down = gpui::MouseDownEvent {
                                        button,
                                        position,
                                        modifiers,
                                        click_count,
                                        first_mouse: false,
                                    };
                                    window.dispatch_event(gpui::PlatformInput::MouseDown(down), cx);
                                    let up = gpui::MouseUpEvent { button, position, modifiers, click_count };
                                    window.dispatch_event(gpui::PlatformInput::MouseUp(up), cx);
                                }
                            })
                            .ok();
                            cx.background_executor().timer(Duration::from_millis(400)).await;
                        }
                        "scroll" => {
                            let n: u32 = arg.parse().unwrap_or(40);
                            for i in 0..n {
                                let down = (i / 20) % 2 == 0;
                                cx.update(|window, cx| {
                                    let size = window.viewport_size();
                                    window.dispatch_event(
                                        gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                                            position: gpui::point(size.width * 0.6, size.height * 0.5),
                                            delta: gpui::ScrollDelta::Pixels(gpui::point(
                                                gpui::px(0.),
                                                gpui::px(if down { -48. } else { 48. }),
                                            )),
                                            modifiers: Default::default(),
                                            touch_phase: gpui::TouchPhase::Moved,
                                            source: gpui::ScrollSource::Pointer,
                                        }),
                                        cx,
                                    );
                                })
                                .ok();
                                cx.background_executor().timer(Duration::from_millis(16)).await;
                            }
                        }
                        "hover" => {
                            let n: u32 = arg.parse().unwrap_or(60);
                            for i in 0..n {
                                cx.update(|window, cx| {
                                    let size = window.viewport_size();
                                    let y = size.height * (0.2 + 0.6 * ((i % 30) as f32 / 30.));
                                    window.dispatch_event(
                                        gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                                            position: gpui::point(size.width * 0.55, y),
                                            pressed_button: None,
                                            modifiers: Default::default(),
                                        }),
                                        cx,
                                    );
                                })
                                .ok();
                                cx.background_executor().timer(Duration::from_millis(16)).await;
                            }
                        }
                        // Two fingers on a trackpad: `swipe:720@900 100@600` goes 720 points right in 900 ms,
                        // back to 100 in 600, and lifts them.
                        "swipe" => {
                            let legs = arg.split_whitespace().filter_map(|leg| leg.split_once('@'));
                            let legs = legs.filter_map(|(x, ms)| Some((x.parse().ok()?, ms.parse().ok()?)));
                            let mut sent = 0.;
                            fingers(gpui::TouchPhase::Started, 0., cx);
                            for (x, ms) in legs.collect::<Vec<(f32, f32)>>() {
                                let (from, started) = (sent, Instant::now());
                                loop {
                                    cx.background_executor().timer(Duration::from_millis(8)).await;
                                    let part = (started.elapsed().as_secs_f32() * 1000. / ms).min(1.);
                                    // A hand starts and stops softly.
                                    let at = from + (x - from) * part * part * (3. - 2. * part);
                                    fingers(gpui::TouchPhase::Moved, at - sent, cx);
                                    sent = at;
                                    if part >= 1. {
                                        break;
                                    }
                                }
                            }
                            fingers(gpui::TouchPhase::Ended, 0., cx);
                        }
                        // `drag:120 8` holds what lies 8 px in from the window's right edge, near its
                        // top, and takes it to the bottom and back over 120 moves.
                        "drag" => {
                            let (n, right) = arg.split_once(' ').unwrap_or((arg, "8"));
                            let (n, right): (u32, f32) =
                                (n.parse().unwrap_or(120), right.parse().unwrap_or(8.));
                            let n = n.max(2);
                            for i in 0..=n + 1 {
                                cx.update(|window, cx| {
                                    let size = window.viewport_size();
                                    let way = 1. - (2. * i.min(n) as f32 / n as f32 - 1.).abs();
                                    let y = gpui::px(70.) + (size.height - gpui::px(80.)) * way;
                                    let position = gpui::point(size.width - gpui::px(right), y);
                                    let button = gpui::MouseButton::Left;
                                    let modifiers = Default::default();
                                    window.dispatch_event(
                                        match i {
                                            0 => gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                                                button,
                                                position,
                                                modifiers,
                                                click_count: 1,
                                                first_mouse: false,
                                            }),
                                            i if i > n => {
                                                gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                                                    button,
                                                    position,
                                                    modifiers,
                                                    click_count: 1,
                                                })
                                            }
                                            _ => gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                                                position,
                                                pressed_button: Some(button),
                                                modifiers,
                                            }),
                                        },
                                        cx,
                                    );
                                })
                                .ok();
                                cx.background_executor().timer(Duration::from_millis(16)).await;
                            }
                        }
                        // `mark:LABEL` holds the window still for whoever weighs it from outside (`scripts/memory-walk.py`),
                        // long enough that what was let go has gone back to the system (`memory::soon`).
                        "mark" => cx.background_executor().timer(Duration::from_millis(2800)).await,
                        "idle" => {
                            let secs: f32 = arg.parse().unwrap_or(5.);
                            cx.background_executor().timer(Duration::from_secs_f32(secs)).await;
                        }
                        _ => tracing::warn!(target: "murdock::bench", "no step `{step}`"),
                    }
                    crate::frames::mark("");
                    tracing::info!(target: "murdock::bench", step = %step, ok = true, ms = at.elapsed().as_millis() as u64, held_ms = HELD.get().as_millis() as u64, http = 0, git = 0, "step");
                    continue;
                }
                crate::frames::mark(&step);
                let ran = this
                    .update_in(cx, |this, window, cx| {
                        tracing::info!(target: "murdock::bench", step = %step, "step start");
                        this.bench_step(&step, window, cx)
                    })
                    .unwrap_or(false);
                cx.background_executor().timer(Duration::from_millis(30)).await;
                let ok = ran && wait_settled(cx).await;
                let settled = at.elapsed().saturating_sub(QUIET);
                tracing::info!(
                    target: "murdock::bench",
                    step = %step,
                    ok,
                    ms = settled.as_millis() as u64,
                    held_ms = HELD.get().as_millis() as u64,
                    http = murdock_core::trace::http_total() - h0,
                    git = murdock_core::trace::git_total() - g0,
                    "step"
                );
            }
            this.update(cx, |_, cx| cx.quit()).ok();
        })
        .detach();
    }

    fn bench_step(&mut self, step: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        tracing::debug!(
            target: "murdock::bench",
            key = ?self.reading.detail_key,
            state = match self.reading.detail() {
                None => "none",
                Some(Load::Loading) => "loading",
                Some(Load::Ready(_)) => "ready",
                Some(Load::Failed(_)) => "failed",
            },
            "before {step}"
        );
        if let Some((kind, arg)) = step.split_once(':') {
            return self.bench_step_of(kind, arg, cx);
        }
        match step {
            "browse" => {
                self.reading.show_pane(super::Pane::Files, cx);
                self.browse(true, cx);
                true
            }
            "back" => self.go_back(false, cx),
            "open-other" => {
                let open = self.reading.detail_key.clone();
                let found = self.repos.iter().enumerate().find_map(|(repo, r)| {
                    r.read.ready()?.iter().find_map(|b| {
                        let id = b.pr.as_ref()?.id;
                        (Some(&DetailKey::Pr { repo, id }) != open.as_ref()).then_some((repo, id))
                    })
                });
                let Some((repo, id)) = found else { return false };
                self.go_in_place(DetailKey::Pr { repo, id }, cx);
                true
            }
            "approve" => {
                let Some(DetailKey::Pr { repo, id }) = self.reading.detail_key.clone() else { return false };
                self.review(repo, id, super::ops::Review::Approve, cx);
                true
            }
            "push" => {
                let found = self.repos.iter().enumerate().find_map(|(repo, r)| {
                    r.read
                        .ready()?
                        .iter()
                        .find(|b| b.pr.is_some() && b.facts.unpushed)
                        .map(|b| (repo, b.branch.clone()))
                });
                let Some((repo, branch)) = found else { return false };
                self.submit_local(repo, (branch, None), false, cx);
                true
            }
            "publish" => {
                let found = self.repos.iter().enumerate().find_map(|(repo, r)| {
                    r.read
                        .ready()?
                        .iter()
                        .find(|b| b.pr.is_none() && b.parent.is_some())
                        .map(|b| (repo, b.branch.clone(), b.parent.clone()))
                });
                let Some((repo, branch, parent)) = found else { return false };
                self.submit_local(repo, (branch, parent), false, cx);
                true
            }
            "run" => {
                self.run_card(cx);
                true
            }
            "open" => {
                let found = self.repos.iter().enumerate().find_map(|(repo, r)| {
                    r.read.ready()?.iter().find_map(|b| b.pr.as_ref().map(|p| (repo, p.id)))
                });
                let Some((repo, id)) = found else { return false };
                self.go_in_place(DetailKey::Pr { repo, id }, cx);
                true
            }
            "edit" => {
                let Some(row) = self.reading.bench_own_comment() else { return false };
                self.edit_comment(row, window, cx);
                self.bench_type("Measured, edited.", cx);
                self.submit_composer(window, cx);
                true
            }
            "resolve" => {
                let Some(row) = self.reading.bench_own_comment() else { return false };
                self.toggle_resolved(row, cx);
                true
            }
            "delete" => {
                let Some(row) = self.reading.bench_own_comment() else { return false };
                let (Some(key), Some(Load::Ready(c))) =
                    (self.reading.detail_key.clone(), self.reading.detail())
                else {
                    return false;
                };
                let Some(crate::change::DiffRow::Comment { id, .. }) = c.rows.get(row) else { return false };
                let id = *id;
                self.delete_on_host(key, id, cx);
                true
            }
            "plan" => {
                let Some(Load::Ready(c)) = self.reading.detail() else { return false };
                let Some(branch) =
                    c.pr.as_ref()
                        .map(|p| p.source_branch.clone())
                        .or_else(|| c.local.as_ref().map(|l| l.branch.clone()))
                else {
                    return false;
                };
                let Some(repo) = self.reading.detail_repo() else { return false };
                self.propose(repo, super::flowcard::Work::Stack(StackOp::Update(branch)), cx);
                true
            }
            "home" => {
                self.pick_tab(None, cx);
                true
            }
            "files" => {
                self.reading.show_pane(super::Pane::Files, cx);
                true
            }
            "whole" => {
                self.expand_whole_file(cx);
                true
            }
            "commit" => {
                let Some(repo) = self.reading.detail_repo() else { return false };
                let Some(Load::Ready(c)) = self.reading.detail() else { return false };
                let Some(sha) = c.commits.first().map(|r| r.commit.sha.clone()) else { return false };
                self.go_in_place(DetailKey::Commit { repo, sha }, cx);
                true
            }
            "comment" | "compose" => {
                let Some(Load::Ready(c)) = self.reading.detail() else { return false };
                let Some(row) = c
                    .rows
                    .iter()
                    .position(|r| matches!(r, crate::change::DiffRow::Line { new_no: Some(_), .. }))
                else {
                    return false;
                };
                self.open_composer(Some(row), window, cx);
                if step == "comment" {
                    self.bench_type("Measured.", cx);
                    self.submit_composer(window, cx);
                }
                true
            }
            "refresh" => {
                self.cards.close_card(cx);
                self.reload_list(cx);
                true
            }
            "draft" => {
                let found = self.repos.iter().enumerate().find_map(|(repo, r)| {
                    r.read
                        .ready()?
                        .iter()
                        .find(|b| b.pr.is_none() && b.parent.is_some())
                        .map(|b| (repo, b.branch.clone()))
                });
                let Some((repo, branch)) = found else { return false };
                self.go_in_place(DetailKey::Draft { repo, branch }, cx);
                true
            }
            "repo" => {
                self.set_place(super::selector::Place::repo(0), cx);
                true
            }
            "all" => {
                self.set_place(super::selector::Place::ALL, cx);
                true
            }
            "settings" => {
                self.open_settings(None, window, cx);
                self.show_settings(crate::settings::Section::Repositories, cx);
                true
            }
            "close-settings" => {
                self.close_settings(window, cx);
                true
            }
            "focus" => {
                self.cards.close_card(cx);
                self.window.focus_read = None;
                self.on_focus(cx);
                true
            }
            other => {
                tracing::warn!(target: "murdock::bench", "no step `{other}`");
                false
            }
        }
    }

    /// `pr:1/12` opens #12 of the second repository, `artifact:3` the page's fourth artifact, `peek:NAME` looks a name up.
    fn bench_step_of(&mut self, kind: &str, arg: &str, cx: &mut Context<Self>) -> bool {
        match kind {
            "pr" => {
                let Some((repo, id)) = arg.split_once('/') else { return false };
                let (Ok(repo), Ok(id)) = (repo.parse(), id.parse()) else { return false };
                self.go_in_place(DetailKey::Pr { repo, id }, cx);
            }
            // A file by its path, of the change or of the repository.
            "file" => self.open_path(arg.to_string(), None, cx),
            "theme" => {
                let Some(theme) = crate::theme::all().find(|t| t.id == arg) else { return false };
                self.pick_theme(theme.id, cx);
            }
            "artifact" => {
                let Ok(at) = arg.parse() else { return false };
                self.open_attachment(at, cx);
            }
            _ => self.peek_name(crate::peek::Asked::of(arg), Default::default(), cx),
        }
        true
    }

    fn bench_type(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(c) = self.composer.as_ref() {
            c.input.update(cx, |f, cx| f.set_text(text, cx));
        }
    }
}

impl super::state::OnScreen {
    pub(super) fn bench_own_comment(&self) -> Option<usize> {
        let Some(Load::Ready(c)) = self.detail() else { return None };
        let mine: Vec<u64> = c
            .source
            .as_ref()?
            .comments
            .iter()
            .filter(|x| x.author_is_me && !x.deleted)
            .map(|x| x.id)
            .collect();
        c.rows
            .iter()
            .rposition(|r| matches!(r, crate::change::DiffRow::Comment { id, .. } if mine.contains(id)))
    }
}
