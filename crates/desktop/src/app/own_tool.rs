//! The card on a name, and the language's own tool that asks a person before it runs: the question, the yes, and the
//! answer when it comes. A card fills in by itself only where it had nothing to show or the person said yes in it, and
//! only while it is untouched. In any other it is one press away.

use std::time::Duration;

use gpui::Context;
use murdock_core::config::RepoRef;
use murdock_core::intel::Lang;
use murdock_core::intel::click::{Click, Patience};
use murdock_core::intel::deps::library;
use murdock_core::intel::exact::{self, Says};
use murdock_core::intel::peek::Peeked;
use murdock_core::intel::ready::{Pace, State, may_download};
use murdock_core::text::sentence;

use super::Main;
use crate::off::Off;
use crate::peek::{self, Tool};
use crate::select;
use crate::settings::names_key;

/// What a card says that needs no yes. `fetches`: one that is missing is on its way.
fn line_of(says: &Says, fetches: bool) -> Option<Tool> {
    let (title, waits) = match says {
        Says::Asks { .. } => return None,
        Says::Fetching { title, megabytes } => (
            title,
            format!("Fetching {title}’s own tool, {megabytes} MB. The answer shows here when it is ready."),
        ),
        Says::Missing { title, why: None } if fetches => {
            (title, format!("Fetching {title}’s own tool. The answer shows here when it is ready."))
        }
        Says::Missing { title, why: None } => {
            return Some(Tool::Over(format!("{title}’s own tool is not here yet.").into()));
        }
        Says::Missing { title, why: Some(why) } => return Some(did_not_come(title, why)),
        Says::Lacks { .. } | Says::Silent { .. } => {
            return says.is_over().map(|why| Tool::Over(sentence(&why).into()));
        }
        Says::Reading { title } => {
            let says = "is reading the project, which takes longest the first time. The answer shows here.";
            (title, format!("{title}’s own tool {says}"))
        }
    };
    Some(Tool::Waits { title: title.clone().into(), says: waits.into() })
}

fn did_not_come(title: &str, why: &str) -> Tool {
    Tool::Over(
        format!("{title}’s own tool did not come: {} It is tried again by itself.", sentence(why)).into(),
    )
}

impl super::state::Peeking {
    fn tool(&mut self) -> Option<&mut Option<Tool>> {
        match &mut self.peek.get_mut()?.state {
            peek::State::Found(found) => Some(&mut found.tool),
            _ => None,
        }
    }

    /// Whether the card on a name has the question.
    pub(super) fn asks(&self) -> bool {
        self.peek.get().is_some_and(
            |open| matches!(&open.state, peek::State::Found(found) if matches!(found.tool, Some(Tool::Asks { .. }))),
        )
    }

    pub(super) fn touch(&mut self) {
        if let Some(open) = self.peek.get_mut() {
            open.touched = true;
        }
    }

    pub(super) fn say_what_it_is(&mut self, cx: &mut Context<Main>) {
        if let Some(Some(Tool::Asks { open, .. })) = self.tool() {
            *open = true;
            crate::frames::notify(cx);
        }
    }
}

impl Main {
    /// What the card says of the tool. The question is a line, whose button puts it. That on a tool the person named
    /// themselves is put in full once for each repository, where nothing was found and no library `fetches` its code or offers to.
    pub(super) fn tool_of(&mut self, found: &Peeked, fetches: bool, cx: &mut Context<Self>) -> Option<Tool> {
        let says = found.tool.as_ref()?;
        // What was not there may be by now, and where the person's own failed, this app's is wanted.
        if let Says::Missing { .. } | Says::Lacks { .. } | Says::Silent { .. } = says {
            self.want_the_tool(Pace::WhenDue, cx);
        }
        let Says::Asks { title, around, mine } = says else { return line_of(says, may_download()) };
        let repository = self.detail_session()?.repo.clone();
        let is_first = mine.is_some() && !fetches && found.is_empty();
        let open = is_first && self.peeking.told_of.insert(repository.full_name());
        let (title, around, mine) = (title.clone().into(), around.clone(), mine.as_deref().cloned());
        Some(Tool::Asks { title, repository: repository.repo.into(), around, mine, open, wrong: None })
    }

    /// Fetches the tool that reads the file of the card, also where only an opened change has such a file.
    fn want_the_tool(&mut self, pace: Pace, cx: &mut Context<Self>) {
        let open = self.peeking.peek.get();
        let asked = open.and_then(|open| {
            let (git, from) = (open.git.as_ref()?, open.pressed.as_ref()?.from.as_ref()?);
            let lang = Lang::of_path_in(git.root(), from)?;
            Some((git.root().to_path_buf(), lang.name().to_string()))
        });
        self.languages.clicked.extend(asked);
        self.catch_up_languages(pace, cx);
    }

    /// The person's yes.
    pub(super) fn allow_the_tool(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.peeking.peek.get().and_then(|p| p.git.as_ref()).map(|g| g.root().to_path_buf())
        else {
            return;
        };
        // Only under the words that say what it means.
        let Some(Some(Tool::Asks { title, around, mine, open: true, .. })) = self.peeking.tool() else {
            return;
        };
        let (title, around, mine) = (title.to_string(), around.clone(), mine.clone());
        let mine: Vec<_> = mine.into_iter().collect();
        let kept = cx.background_executor().off(move || exact::allow_mine(&root, &around, &mine));
        cx.spawn(async move |this, cx| {
            let kept = kept.await;
            this.update(cx, |this, cx| {
                match kept {
                    Ok(_) => {
                        this.peeking.by_itself = Default::default();
                        this.want_the_tool(Pace::Now, cx);
                        if let Some(tool) = this.peeking.tool() {
                            // What it is of is known in a moment: `ask_the_tool`.
                            *tool = line_of(&Says::Reading { title }, true);
                        }
                        if let Some(open) = this.peeking.peek.get_mut() {
                            open.said_yes = true;
                        }
                        this.ask_the_tool(cx);
                    }
                    Err(e) => {
                        if let Some(Some(Tool::Asks { wrong, .. })) = this.peeking.tool() {
                            *wrong = Some(format!("{e:#}").into());
                        }
                    }
                }
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
        crate::frames::notify(cx);
    }

    /// The same yes or its end, from the settings, where the words that say what it means stand over the switch.
    /// `around`: the repositories it lies in, as the switch names them.
    pub(crate) fn let_tools_run(
        &mut self,
        repo: &RepoRef,
        around: Vec<String>,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        let name = repo.full_name();
        let Some(root) = self.languages.clone_of(&name) else { return };
        self.keep_a_yes(name, on, cx, move || match on {
            true => exact::allow(&root, &around).map(drop),
            false => exact::repository_of(&root).map_or(Ok(()), |repository| exact::take_back(&repository)),
        });
    }

    /// Its end for a repository that is on no list, known by its clone.
    pub(crate) fn end_tools_in(&mut self, repository: exact::Repository, cx: &mut Context<Self>) {
        let name = repository.clone.display().to_string();
        self.keep_a_yes(name, false, cx, move || exact::take_back(&repository));
    }

    /// The end of every yes to a library's name being told, for a repository.
    pub(crate) fn end_telling_names(&mut self, repository: exact::Repository, cx: &mut Context<Self>) {
        let name = names_key(&repository);
        self.keep_a_yes(name, false, cx, move || library::take_back(&repository));
    }

    fn keep_a_yes(
        &mut self,
        name: String,
        on: bool,
        cx: &mut Context<Self>,
        keep: impl FnOnce() -> anyhow::Result<()> + Send + 'static,
    ) {
        let Some(settings) = &mut self.settings else { return };
        // The press before is still being written.
        if settings.picker.tools.contains_key(&name) {
            return;
        }
        settings.picker.tools.insert(name.clone(), on);
        let kept = cx.background_executor().off(keep);
        cx.spawn(async move |this, cx| {
            let kept = kept.await;
            this.update(cx, |this, cx| {
                this.peeking.by_itself = Default::default();
                if let Err(e) = kept {
                    this.with_settings(|s| _ = s.picker.tools.remove(&name));
                    this.fail_with("save that", &e);
                }
                this.catch_up_languages(Pace::Now, cx);
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
        crate::frames::notify(cx);
    }

    /// A tool stands otherwise than it did.
    pub(super) fn tool_told(&mut self, title: &str, now: &State, cx: &mut Context<Self>) {
        let waits = matches!(self.peeking.tool(), Some(Some(Tool::Waits { .. })));
        let waits_for_it = self.peeking.peek.get().is_some_and(|open| open.waits_for_tool(title));
        match now {
            State::Here if waits_for_it => self.ask_the_tool(cx),
            State::Here if !waits => self.ask_the_card_again(cx),
            State::Lacks { why } if waits_for_it => self.tool_says(Tool::Over(sentence(why).into()), cx),
            State::Failed { why, .. } if waits_for_it => self.tool_says(did_not_come(title, why), cx),
            _ => {}
        }
    }

    fn tool_says(&mut self, says: Tool, cx: &mut Context<Self>) {
        if let Some(tool) = self.peeking.tool() {
            *tool = Some(says);
        }
        crate::frames::notify(cx);
    }

    /// Asks it what the card is about.
    fn ask_the_tool(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.peeking.peek.get() else { return };
        let (Some(git), Some(pressed)) = (open.git.clone(), open.pressed.clone()) else { return };
        let asked = cx.background_executor().off(move || Click::new((*git).clone(), pressed, Patience::CARD));
        self.peeking.peek_tool = Some(cx.spawn(async move |this, cx| {
            let click = asked.await;
            this.update(cx, |this, cx| this.wait_for_the_tool(click, cx)).ok();
        }));
    }

    /// Shows its answer when it comes. A card that closes ends the wait.
    pub(super) fn wait_for_the_tool(&mut self, click: Click, cx: &mut Context<Self>) {
        match click.says() {
            // It is told when that is over.
            Some(says @ (Says::Fetching { .. } | Says::Missing { .. })) => {
                let says = match says {
                    Says::Missing { title, .. } => Says::Missing { title, why: None },
                    says => says,
                };
                return line_of(&says, may_download()).map_or((), |says| self.tool_says(says, cx));
            }
            Some(says @ Says::Lacks { .. }) => {
                return line_of(&says, false).map_or((), |says| self.tool_says(says, cx));
            }
            Some(Says::Asks { title, around, mine }) => {
                // The yes went meanwhile.
                let Some(session) = self.detail_session() else { return };
                let repository = session.repo.repo.clone().into();
                let (title, mine) = (title.into(), mine.map(|mine| *mine));
                return self
                    .tool_says(Tool::Asks { title, repository, around, mine, open: false, wrong: None }, cx);
            }
            says => {
                if let Some(says) = says.and_then(|says| line_of(&says, false)) {
                    self.tool_says(says, cx);
                }
            }
        }
        let Some(title) = click.asked().map(str::to_string) else {
            if let Some(Some(Tool::Waits { title, .. })) = self.peeking.tool() {
                let says = format!("{title}’s own tool does not read this file.");
                self.tool_says(Tool::Over(says.into()), cx);
            }
            return;
        };
        let Some(git) = self.peeking.peek.get().and_then(|p| p.git.clone()) else { return };
        self.peeking.peek_tool = Some(cx.spawn(async move |this, cx| {
            let mut click = click;
            let (found, body, why) = loop {
                let git = git.clone();
                let (asked, late) = cx
                    .background_executor()
                    .off(move || {
                        let late = click.late(Duration::from_millis(500));
                        let late = late.map(|found| {
                            let body =
                                found.found.first().map(|d| peek::colours(&git, d)).unwrap_or_default();
                            (found, body, click.silent())
                        });
                        (click, late)
                    })
                    .await;
                click = asked;
                if let Some(late) = late {
                    break late;
                }
            };
            this.update(cx, |this, cx| match found.is_empty() {
                true => {
                    let alone = this.peeking.peek.get().is_none_or(|open| open.showing().is_none());
                    let why = why.and_then(|says| says.is_over());
                    if why.is_some() {
                        this.want_the_tool(Pace::WhenDue, cx);
                    }
                    let says = match why {
                        Some(why) => sentence(&why),
                        None if alone => format!("{title}’s own tool does not find it either."),
                        None => format!("{title}’s own tool does not say which one it is."),
                    };
                    this.tool_says(Tool::Over(says.into()), cx);
                }
                false => this.tool_found(&title, found, body, cx),
            })
            .ok();
        }));
    }

    fn tool_found(&mut self, title: &str, exact: Peeked, body: peek::Body, cx: &mut Context<Self>) {
        let selects = self.code.selection.is_some_and(|s| !s.is_empty() && select::column::is_over(s.column));
        let Some(open) = self.peeking.peek.get_mut() else { return };
        let moved = open.scroll.offset().y != gpui::px(0.);
        open.tell(title, exact, body, !selects && !moved);
        crate::frames::notify(cx);
    }

    pub(super) fn show_what_the_tool_found(&mut self, cx: &mut Context<Self>) {
        let Some(tool) = self.peeking.tool() else { return };
        let Some(Tool::Found(_, exact)) = tool.take_if(|t| matches!(t, Tool::Found(..))) else { return };
        let Some(open) = self.peeking.peek.get_mut() else { return };
        if let peek::State::Found(shown) = &mut open.state {
            shown.peeked = Peeked { indexed: shown.peeked.indexed, ..*exact };
            (shown.place, shown.asked, shown.code) = (None, None, None);
        }
        self.peeking.pick_peek(0, cx);
    }
}
