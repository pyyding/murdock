use crate::off::Off;
use crate::select;
use crate::typo::{Role, Typeset};
use gpui::{Context, Div, FontWeight, SharedString, div, prelude::*, px};
use murdock_core::brand::{CLI, NAME};
use murdock_core::intel::Lang;
use murdock_core::intel::exact;
use murdock_core::intel::pack::{self, Origin};
use murdock_core::intel::pack_source::{self as source, Ask};
use murdock_core::intel::ready::{self, Language, Pace, Plain, Ready, State as Stands};
use murdock_core::intel::taught;
use murdock_core::text;

use super::Section;
use crate::app::Main;
use crate::settings::widgets::*;
use crate::theme::{Theme, mono};
use crate::ui::*;

#[derive(Default)]
pub struct State {
    /// What the picked repositories need, as `Main::languages` read it last.
    pub ready: std::sync::Arc<Ready>,
    pub busy: Option<String>,
    pub error: Option<String>,
    pub done: Option<String>,
}

static AUTO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static FETCHES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn load_auto(ui: &murdock_core::config::Ui) {
    AUTO.store(ui.auto_packs(), std::sync::atomic::Ordering::Relaxed);
    FETCHES.store(ui.fetch_libraries(), std::sync::atomic::Ordering::Relaxed);
}

pub fn auto() -> bool {
    AUTO.load(std::sync::atomic::Ordering::Relaxed)
}

pub(super) fn lang_id(name: &str) -> gpui::ElementId {
    gpui::ElementId::Name(format!("lang-{name}").into())
}

impl super::Settings {
    /// The app has hundreds: a row is for one that a repository has files in, or that a person has to do with.
    pub(super) fn has_row(&self, lang: &Lang) -> bool {
        let p = lang.pack();
        let is_used = self.languages.ready.of(&p.manifest.name).is_some();
        p.origin != Origin::Bundled || is_used || p.is_hung() || p.known_problem().is_some()
    }

    pub(super) fn languages_pane(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let state = &self.languages;
        let busy = state.busy.is_some();
        let all = Lang::all();
        let named = all.iter().filter(|l| l.looks_up()).count();
        let mut list = card();
        let (mut shown, mut others) = (0, 0);
        for lang in Lang::every() {
            let p = lang.pack();
            let read = all.contains(&lang);
            if !read && !matches!(p.origin, Origin::Installed(_)) {
                continue;
            }
            if !self.has_row(&lang) {
                others += 1;
                continue;
            }
            shown += 1;
            let taught = state.ready.taught.iter().find(|row| p.is_taught() && row.name == p.manifest.name);
            list = list.row(row_of(t, lang, read, taught, busy, cx));
        }
        for row in state.ready.taught.iter().filter(|row| row.is_only_a_tool) {
            shown += 1;
            list = list.row(tool_row(t, row, busy, cx));
        }
        for row in &state.ready.taught {
            if let taught::Stands::NotRead { why } = &row.stands {
                shown += 1;
                list = list.row(not_read(
                    t,
                    row.name.clone(),
                    "not read",
                    format!("Taught by you, and not yet right. {why}"),
                ));
            }
        }
        for (what, why) in pack::refused() {
            shown += 1;
            list = list.row(not_read(t, what, "not loaded", why));
        }

        let mut more = card();
        let mut offered = 0;
        let ready = &state.ready;
        for pin in &ready.pins {
            offered += 1;
            let ask = Ask { what: pin.language.clone(), rev: Some(pin.version.clone()), ..Ask::default() };
            more = more.row(offer(
                t,
                &format!("pin-{}-{}", pin.repository, pin.language),
                &pin.language,
                &pin.version,
                format!("{} asks for this version, which this machine does not have", pin.repository),
                (!busy).then_some(ask),
                cx,
            ));
        }
        // What their files are in first.
        let files = |e: &source::Entry| ready.of(&e.name).map_or(0, |l| l.files);
        // Those of the fetched list are hundreds: only what a repository needs.
        let mut entries: Vec<_> = source::every()
            .filter(|e| Lang::named(&e.name).is_none() && (e.listed.is_none() || files(e) > 0))
            .collect();
        entries.sort_by_key(|e| std::cmp::Reverse(files(e)));
        let needed = entries.first().is_some_and(|e| files(e) > 0);
        for entry in entries {
            offered += 1;
            let found = ready.of(&entry.name);
            let why = match found {
                Some(Language { state: Stands::Failed { why, .. }, .. }) => {
                    format!("{why}. It is tried again by itself")
                }
                Some(l) => format!(
                    "{} {} plain without it",
                    files_in(l.files, &l.repositories),
                    if l.files == 1 { "is" } else { "are" }
                ),
                None => format!(
                    "reads {}",
                    entry
                        .claims()
                        .iter()
                        .map(|e| murdock_core::intel::lang::shown(e))
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
            };
            let fetching = found.is_some_and(|l| l.state == Stands::Fetching);
            let ask = Ask { what: entry.name.clone(), ..Ask::default() };
            more = more.row(offer(
                t,
                &format!("add-{}", entry.name),
                entry.listed.as_ref().map_or(&entry.name, |l| &l.title),
                &entry.version(),
                why,
                (!busy && !fetching).then_some(ask),
                cx,
            ));
        }

        let status = match (&state.busy, &state.error, &state.done) {
            (Some(what), ..) => Some(banner(t, Tone::Neutral, format!("{what}…"))),
            (None, Some(e), _) => Some(banner(t, Tone::Danger, e.clone())),
            (None, None, Some(done)) => Some(banner(t, Tone::Success, done.clone())),
            _ => None,
        };
        let auto = auto();
        // What is there to fetch by itself: nothing, where every language is in the app.
        let mut switch = card();
        if source::has_more() {
            switch = switch.row(
                switch_row(
                    t,
                    "packs-auto",
                    auto,
                    "Add languages by themselves",
                    "When a repository or a change has files in one of the languages below, what reads them is downloaded without asking. Only the exact files the app already knows are taken. A language you add from an address of your own is never added this way.",
                )
                .on_click(cx.listener(move |this, _, _, cx| this.pick_auto_packs(!auto, cx))),
            );
        }
        let fetches = FETCHES.load(std::sync::atomic::Ordering::Relaxed);
        let switch = switch.row(
            switch_row(
                t,
                "libraries-fetch",
                fetches,
                "Fetch a library’s code when you click into it",
                format!("When a name you {CLICK} is from a library that is not on this computer, that one library is downloaded at the version your lock file has, and read here. Its registry sees which library and version it is. Where nothing here says that the library is a public one, you are asked first. Nothing of a library is ever run."),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.pick_fetch_libraries(!fetches, cx))),
        );
        pane()
            .child(pane_header(t, Section::Languages.title(), Section::Languages.about()))
            .children(status)
            .child(switch.draw(t))
            .children((shown > 0).then(|| {
                list.heading(format!("{} languages · {CLICK} finds declarations in {named}", all.len()))
                    .draw(t)
            }))
            .children((others > 0).then(|| note(t, in_the_app(others, shown > 0))))
            .children((offered > 0).then(|| {
                more.heading(match needed || !ready.pins.is_empty() {
                    true => "Your repositories could use",
                    false => "More languages",
                })
                .draw(t)
            }))
            .children(stay_plain(&ready.without).map(|says| note(t, says)))
            .child(note(
                t,
                "Each language is a small add-on, called a language pack. In it is a parser: the part \
                     that reads code and tells a name from a comment. It is walled off: it gets the code it \
                     is to read, and can reach neither your files nor the network.",
            ))
            .child(note(t, about_tools()))
            .children(ready.tools.iter().filter_map(trouble_of).map(|why| note(t, why)))
            .child(note(
                t,
                format!(
                    "In a terminal, `{CLI} packs add URL` adds any other language from the GitHub \
                     repository of its parser, `{CLI} packs pin NAME VERSION` keeps a project on one \
                     version, in `.murdock/packs.toml`, and `{CLI} packs update` looks for newer ones."
                ),
            ))
            .child(note(
                t,
                format!(
                    "Your own coding agent can teach {NAME} a language that is not here: have it run `{CLI} packs \
                     teach LANGUAGE`, which says all it has to do. It writes one small folder in your settings. \
                     {NAME} sends none of it, and downloads something for it only where that folder names the \
                     language’s own tool by its address."
                ),
            ))
    }
}

/// The languages' own tools: what they are for, and where they are turned on.
fn about_tools() -> String {
    let mut reads: Vec<String> =
        exact::servers().iter().flat_map(|s| s.languages.keys()).map(|name| ready::written(name)).collect();
    reads.sort();
    format!(
        "{} asks the language’s own tool where a name is declared: the one you have on this computer, or else one that \
         {NAME} fetches, for {}. You turn it on for each repository, on the card of a name or in Settings › \
         Repositories. Until then nothing of it is downloaded or started.",
        exact_click(),
        text::and(&reads.iter().map(String::as_str).collect::<Vec<_>>()),
    )
}

fn trouble_of(tool: &ready::Tool) -> Option<String> {
    match &tool.state {
        Stands::Failed { why, .. } => {
            Some(format!("{}’s own tool is not here yet: {why}. It is tried again by itself.", tool.title))
        }
        _ => {
            let why = tool.trouble.as_ref()?;
            Some(format!("{}’s own tool gave no answers the last time: {why}.", tool.title))
        }
    }
}

/// What there is to say of a tool that the person named.
fn tool_says(tool: &taught::Tool) -> Vec<String> {
    let runs = tool.runs.as_ref().map(|runs| {
        let runs = murdock_core::text::truncate(runs, 200);
        format!("Its own tool is yours too: “{runs}”. It is asked in the repositories where you said yes to it, on the card of a name.")
    });
    let why = tool.why.as_ref().map(|why| match runs {
        Some(_) => format!("That is as it was when it passed. Its row was changed since: {why}"),
        None => format!("Its own tool, by you, is not used: {why}"),
    });
    runs.into_iter().chain(why).collect()
}

fn name_cell(ink: gpui::Hsla, name: String) -> Div {
    div()
        .w(px(NAME_W))
        .flex_shrink_0()
        .font_weight(FontWeight::MEDIUM)
        .text_color(ink)
        .child(select::read(name))
}

/// A language that is read here by itself, whose tool the person named.
fn tool_row(t: &Theme, row: &taught::Row, busy: bool, cx: &mut Context<Main>) -> impl IntoElement {
    let name = row.name.clone();
    let line = div()
        .flex()
        .items_center()
        .gap_3()
        .child(name_cell(t.text, row.name.clone()))
        .child(div().flex_1())
        .child(
            div()
                .flex_none()
                .font_family(mono())
                .typeset(t, Role::Meta)
                .child(select::read("tool by you").beside()),
        )
        .children(row.tool.as_ref().is_some_and(|tool| tool.runs.is_some()).then(|| {
            button(SharedString::from(format!("remove-tool-{name}")), "Remove")
                .small()
                .outlined()
                .disabled(busy)
                .tooltip("It is not asked any more. The folder that names it stays")
                .on_click(cx.listener(move |this, _, _, cx| this.remove_pack(name.clone(), cx)))
        }));
    let says = row.tool.iter().flat_map(tool_says).map(|says| note(t, says).pl(px(NAME_W + 12.)));
    div().flex().flex_col().gap_0p5().px_3().py_2().child(line).children(says)
}

fn not_read(t: &Theme, what: String, stands: &'static str, why: String) -> impl IntoElement {
    let name = div().w(px(NAME_W)).flex_shrink_0().text_color(t.text).child(select::read(what));
    let line = div().flex().items_center().gap_3().child(name).child(div().flex_1());
    let line = line.child(pill(stands, Tone::Danger).no_dot());
    div().flex().flex_col().gap_0p5().px_3().py_2().child(line).child(note(t, why).pl(px(NAME_W + 12.)))
}

fn row_of(
    t: &Theme,
    lang: Lang,
    read: bool,
    taught: Option<&taught::Row>,
    busy: bool,
    cx: &mut Context<Main>,
) -> impl IntoElement {
    let p = lang.pack();
    let m = &p.manifest;
    let extensions = SharedString::from(
        lang.extensions().iter().map(|e| murdock_core::intel::lang::shown(e)).collect::<Vec<_>>().join("  "),
    );
    let installed = matches!(p.origin, Origin::Installed(_));
    let origin = match (p.is_taught(), installed) {
        (true, _) => "taught by you".to_string(),
        (_, true) => format!("{} · installed", m.version),
        _ => format!("{} · bundled", m.version),
    };
    let origin = SharedString::from(format!("{origin}{}", if read { "" } else { " · not read" }));
    let id = lang_id(&format!("{}@{}", m.name, m.version));
    let key = p.key();
    let (name, version) = (m.name.clone(), m.version.clone());
    let mut line = div()
        .flex()
        .items_center()
        .gap_3()
        .child(name_cell(if read { t.text } else { t.text_muted }, m.name.clone()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .font_family(mono())
                .typeset(t, Role::Meta)
                .child(select::read(extensions).beside()),
        )
        .child(
            div().flex_none().font_family(mono()).typeset(t, Role::Meta).child(select::read(origin).beside()),
        )
        .child(match lang.indexed() {
            true => pill(format!("colours · {CLICK}"), Tone::Accent).no_dot(),
            false => pill("colours", Tone::Neutral).no_dot(),
        });
    if installed && !read {
        line = line.child(
            button(SharedString::from(format!("use-{key}")), "Use")
                .small()
                .outlined()
                .disabled(busy)
                .tooltip("Read this version wherever a project does not pin another")
                .on_click(
                    cx.listener(move |this, _, _, cx| this.use_pack(name.clone(), version.clone(), cx)),
                ),
        );
    }
    // Where a version the person added is here too, that one is what can go.
    let has_added = || {
        let every = Lang::every();
        every.iter().any(|l| l.name() == lang.name() && matches!(l.pack().origin, Origin::Installed(_)))
    };
    if installed || read && !has_added() {
        let spec = key.clone();
        line = line.child(
            button(SharedString::from(format!("remove-{key}")), "Remove")
                .small()
                .outlined()
                .disabled(busy)
                .tooltip(match (p.is_taught(), installed) {
                    (true, _) => "Its files are plain again. The folder that teaches it stays",
                    (_, true) => "Stop trusting this pack and delete it",
                    _ => "Its files are plain until you add it again",
                })
                .on_click(cx.listener(move |this, _, _, cx| this.remove_pack(spec.clone(), cx))),
        );
    }
    let mut item = div().id(id.clone()).flex().flex_col().flex_shrink_0().gap_0p5().px_3().py_2().child(line);
    if !lang.note().is_empty() {
        item = item.child(note(t, lang.note()).pl(px(NAME_W + 12.)));
    }
    for says in taught.and_then(|row| row.tool.as_ref()).into_iter().flat_map(tool_says) {
        item = item.child(note(t, says).pl(px(NAME_W + 12.)));
    }
    if let Some(taught::Stands::Other { why }) = taught.map(|row| &row.stands) {
        let says = format!("Read as it was when it passed. Its files were changed since: {why}");
        item = item.child(note(t, says).pl(px(NAME_W + 12.)));
    }
    if let Some(why) = p.known_problem() {
        item = item.child(note(t, format!("Not loaded: {why}")).pl(px(NAME_W + 12.)));
    }
    if p.is_hung() {
        let says = format!("Put away, as it got stuck on a file: {}", p.again());
        item = item.child(note(t, says).pl(px(NAME_W + 12.)));
    }
    mark_lit(t, item, &id)
}

#[allow(clippy::too_many_arguments)]
fn offer(
    t: &Theme,
    id: &str,
    name: &str,
    version: &str,
    why: String,
    // None while it cannot be asked for.
    ask: Option<Ask>,
    cx: &mut Context<Main>,
) -> impl IntoElement {
    div().flex().flex_col().gap_0p5().px_3().py_2().child(
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(name_cell(t.text, name.to_string()))
            .child(div().flex_1().min_w_0().typeset(t, Role::Meta).child(select::read(why).beside()))
            .child(
                div()
                    .flex_none()
                    .font_family(mono())
                    .typeset(t, Role::Meta)
                    .child(select::read(version.to_string()).beside()),
            )
            .child(
                button(SharedString::from(id.to_string()), "Add")
                    .small()
                    .outlined()
                    .disabled(ask.is_none())
                    .tooltip("Download it, check that it is the exact file the app knows, and use it")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(ask) = ask.clone() {
                            this.add_pack(ask, cx);
                        }
                    })),
            ),
    )
}

/// The languages of the app that no repository has files in.
fn in_the_app(others: usize, more: bool) -> String {
    let (more, them) = (if more { " more" } else { "" }, if others == 1 { "it" } else { "them" });
    format!(
        "{others}{more} language{} in the app. A file in one of {them} is read as soon as a repository or a change has \
         one, and nothing is downloaded for it.",
        if others == 1 { " is" } else { "s are" }
    )
}

/// The languages in the picked repositories that nothing here can read.
fn stay_plain(without: &[Plain]) -> Option<String> {
    let names: Vec<String> = without.iter().map(|p| ready::written(&p.name)).collect();
    let names = murdock_core::text::and(&names.iter().map(String::as_str).collect::<Vec<_>>());
    (!names.is_empty()).then(|| {
        format!("{names} files in your repositories stay plain: there is no language pack for them yet.")
    })
}

fn files_in(files: usize, repositories: &[String]) -> String {
    let place = match repositories {
        [] => "an open change".to_string(),
        [first, second, rest @ ..] if rest.len() > 1 => {
            format!("{first}, {second} and {} more", rest.len())
        }
        all => murdock_core::text::and(&all.iter().map(String::as_str).collect::<Vec<_>>()),
    };
    format!("{files} file{} in {place}", if files == 1 { "" } else { "s" })
}

const NAME_W: f32 = 120.;
pub(crate) const CLICK: &str = if cfg!(target_os = "macos") { "⌘-click" } else { "Ctrl-click" };

/// "Exact ⌘-click", as every place that turns it on calls it.
pub(crate) fn exact_click() -> String {
    format!("Exact {CLICK}")
}

impl Main {
    fn packs_write(
        &mut self,
        doing: String,
        work: impl FnOnce(&std::path::Path) -> anyhow::Result<String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = &mut self.settings else { return };
        if s.languages.busy.is_some() {
            return;
        }
        s.languages.busy = Some(doing.clone());
        s.languages.error = None;
        s.languages.done = None;
        crate::frames::notify(cx);
        let task = cx.background_executor().off(move || {
            let dir = pack::installed_dir()
                .ok_or_else(|| anyhow::anyhow!("no config directory to keep packs in"))?;
            let out = murdock_core::trace::Flow::run("packs-settings", &doing, || work(&dir))?;
            murdock_core::intel::lang::reload();
            anyhow::Ok(out)
        });
        cx.spawn(async move |this, cx| {
            let out = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(s) = &mut this.settings {
                    s.languages.busy = None;
                    match out {
                        Ok(done) => s.languages.done = Some(done),
                        Err(e) => s.languages.error = Some(format!("{e:#}")),
                    }
                }
                this.catch_up_languages(Pace::WhenDue, cx);
                this.reread_open_change(cx);
                crate::frames::notify(cx);
            });
        })
        .detach();
    }

    pub(crate) fn add_pack(&mut self, ask: Ask, cx: &mut Context<Self>) {
        let doing = match &ask.rev {
            Some(rev) => format!("Adding {} {rev}", ask.what),
            None => format!("Adding {}", ask.what),
        };
        self.packs_write(
            doing,
            move |dir| {
                if let Some(version) = source::from_app(&ask, dir)? {
                    return Ok(format!("{} {version} reads its files again", ask.what));
                }
                let fetched = source::fetch(&ask, &source::http_get)?;
                pack::install(&fetched.pack, dir)?;
                let m = &fetched.pack.manifest;
                Ok(format!("{} {} added: its files are coloured from now on", m.name, m.version))
            },
            cx,
        );
    }

    pub(crate) fn remove_pack(&mut self, spec: String, cx: &mut Context<Self>) {
        self.packs_write(
            format!("Removing {spec}"),
            move |dir| {
                let name = spec.strip_suffix("@taught").unwrap_or(&spec);
                match taught::folder().filter(|all| taught::is_taught(name, all, dir)) {
                    Some(languages) => taught::remove(name, &languages, dir)?,
                    None => _ = pack::remove(&spec, dir)?,
                }
                Ok(format!("{name} removed"))
            },
            cx,
        );
    }

    pub(crate) fn use_pack(&mut self, name: String, version: String, cx: &mut Context<Self>) {
        self.packs_write(
            format!("Switching {name} to {version}"),
            move |dir| {
                pack::set_use(&name, Some(&version), dir)?;
                Ok(format!("{name} {version} is read from now on"))
            },
            cx,
        );
    }

    pub(crate) fn pick_auto_packs(&mut self, on: bool, cx: &mut Context<Self>) {
        let wrote = murdock_core::config::Config::write_auto_packs(on);
        if wrote.is_ok() {
            AUTO.store(on, std::sync::atomic::Ordering::Relaxed);
        }
        self.after_config_write(
            wrote,
            format!("adding languages by themselves {}", if on { "on" } else { "off" }),
            cx,
        );
        self.catch_up_languages(Pace::Now, cx);
        crate::frames::notify(cx);
    }

    pub(crate) fn pick_fetch_libraries(&mut self, on: bool, cx: &mut Context<Self>) {
        let wrote = murdock_core::config::Config::write_fetch_libraries(on);
        if wrote.is_ok() {
            FETCHES.store(on, std::sync::atomic::Ordering::Relaxed);
        }
        let says = format!("fetching a library’s code {}", if on { "on" } else { "off" });
        self.after_config_write(wrote, says, cx);
    }

    pub(crate) fn reload_packs(&mut self, cx: &mut Context<Self>) {
        let task = cx.background_executor().off(murdock_core::intel::lang::reload);
        cx.spawn(async move |this, cx| {
            task.await;
            let _ = this.update(cx, |this, cx| {
                this.read_languages(cx);
                this.reread_open_change(cx);
                crate::frames::notify(cx);
            });
        })
        .detach();
    }
}
