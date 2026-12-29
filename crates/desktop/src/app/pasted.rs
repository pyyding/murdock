use super::{Load, Main, composer::Composer};
use crate::field::Paste;
use crate::off::Off;
use crate::pictures::still;
use crate::rule::{Parts, Ruled as _, Side};
use crate::session::Session;
use crate::{
    field::TextField,
    theme::Theme,
    typo::{Size, Typeset},
    ui::{Button, Tips, button},
};
use gpui::prelude::*;
use gpui::{ClickEvent, ClipboardEntry, Context, Div, Entity, PathPromptOptions, StyleRefinement, div, px};
use murdock_core::artifact_files::goes::{self, Goes};
use murdock_core::review::{attachments::Store, kept_files};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Pasted {
    short: String,
    href: String,
}

/// The first picture that was copied.
pub(super) fn picture_in(item: gpui::ClipboardItem) -> Option<gpui::Image> {
    item.into_entries().find_map(|entry| match entry {
        ClipboardEntry::Image(image) => Some(image),
        _ => None,
    })
}

impl Pasted {
    fn new(href: &str) -> Option<Self> {
        let name =
            Path::new(href.strip_prefix("file://")?).file_name()?.to_str().filter(|n| Store::is_ref(n))?;
        let (hash, ext) = name.split_once('.')?;
        Some(Pasted { short: format!("picture:{}.{ext}", &hash[..8]), href: href.into() })
    }

    fn file(&self) -> &Path {
        Path::new(self.href.trim_start_matches("file://"))
    }

    fn target(of: &str) -> String {
        format!("]({of})")
    }
}

/// Where a dragged thing would land: a line on that side.
pub(super) fn drop_line(
    t: &Theme,
    side: Side,
) -> impl Fn(StyleRefinement) -> StyleRefinement + Clone + use<> {
    let accent = t.accent;
    move |style| style.rule(side, Parts::DropHere, accent)
}

pub(super) fn shorten(text: &str) -> (String, Vec<Pasted>) {
    let hrefs = text.match_indices("](file://").map(|(at, _)| {
        let rest = &text[at + 2..];
        &rest[..rest.find(')').unwrap_or(rest.len())]
    });
    let mut found: Vec<Pasted> = Vec::new();
    for p in hrefs.filter_map(Pasted::new) {
        if !found.contains(&p) {
            found.push(p);
        }
    }
    let short = found
        .iter()
        .fold(text.to_string(), |s, p| s.replace(&Pasted::target(&p.href), &Pasted::target(&p.short)));
    (short, found)
}

pub(super) fn lengthen(text: &str, pictures: &[Pasted]) -> String {
    pictures.iter().fold(text.into(), |s, p| s.replace(&Pasted::target(&p.short), &Pasted::target(&p.href)))
}

fn without(text: &str, short: &str) -> String {
    let target = Pasted::target(short);
    let mut lines: Vec<&str> = text.lines().collect();
    lines.retain(|l| !(l.ends_with(&target) && l.starts_with("![")));
    let mut out = lines.join("\n");
    while let Some(end) = out.find(&target) {
        let start = out[..end].rfind("![").unwrap_or(end);
        out.replace_range(start..end + target.len(), "");
    }
    out
}

impl Composer {
    fn pasted(&self, cx: &gpui::App) -> Vec<Pasted> {
        let text = self.input.read(cx).text(cx);
        self.pictures.iter().filter(|p| text.contains(&Pasted::target(&p.short))).cloned().collect()
    }

    pub(super) fn count_pictures(&mut self, cx: &gpui::App) -> bool {
        let now = self.pasted(cx).len();
        std::mem::replace(&mut self.pictured, now) != now
    }
}

impl Main {
    /// Where a picture added to the open page goes; none where it is on no host.
    pub(super) fn files_go(&self) -> Option<&Goes> {
        match self.reading.detail() {
            Some(Load::Ready(c)) => c.source.as_ref().map(|s| &s.files_go),
            _ => None,
        }
    }

    pub(super) fn takes_pictures(&self) -> bool {
        self.files_go().is_some_and(Goes::takes)
    }

    /// The open page's answer changed in Settings.
    pub(crate) fn files_go_to(&mut self, session: &Arc<Session>, goes: Goes) {
        if self.detail_session().is_some_and(|s| Arc::ptr_eq(&s, session))
            && let Some(Load::Ready(c)) = self.reading.detail_mut()
            && let Some(source) = c.source.as_mut()
        {
            source.files_go = goes;
        }
    }

    /// The button that helps where the open page takes no picture.
    pub(super) fn files_fix(&self, id: &'static str, cx: &mut Context<Self>) -> Option<Button> {
        let fix = self.files_go()?.fix()?;
        let session = self.detail_session()?;
        let connection = session.config.connection_of(&session.repo).ok()?.id();
        Some(Self::fix_button(id, connection, fix, cx))
    }

    fn pictures_refused(&self) -> String {
        match self.files_go().and_then(Goes::why_not) {
            Some(why) => why.not_added(),
            None => goes::Why::NoPlace { tries: false }.not_added(),
        }
    }

    /// `el` takes pictures dragged in from another window or from this one's artifacts, and looks like `over` while
    /// they are held above it.
    pub(super) fn takes_dropped<E: InteractiveElement>(
        el: E,
        over: impl Fn(StyleRefinement) -> StyleRefinement + Clone + 'static,
        on: impl Fn(&mut Self, Vec<PathBuf>, &mut Context<Self>) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> E {
        let me = cx.entity();
        murdock_kit::drop::takes_files(el, over, move |files, _, cx| {
            me.update(cx, |this, cx| on(this, files.to_vec(), cx))
        })
    }

    pub(super) fn takes_pasted(
        &self,
        around: Div,
        field: &Entity<TextField>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let (pasted, dropped) = (field.clone(), field.clone());
        let (takes, line) = (self.takes_pictures(), drop_line(t, Side::Bottom));
        let over = move |s: StyleRefinement| if takes { line(s) } else { s };
        let put =
            move |this: &mut Self, files, cx: &mut Context<Self>| this.put_pictures(&dropped, files, cx);
        Self::takes_dropped(around, over, put, cx).capture_action(cx.listener(
            move |this, _: &Paste, _, cx| {
                if this.paste_into(&pasted, cx) {
                    cx.stop_propagation();
                }
            },
        ))
    }

    fn paste_into(&mut self, field: &Entity<TextField>, cx: &mut Context<Self>) -> bool {
        let Some(item) = cx.read_from_clipboard() else { return false };
        if item.text().is_some_and(|t| !t.is_empty()) {
            return false;
        }
        let Some(image) = picture_in(item) else { return false };
        match super::composer::pasted_file(&image) {
            Ok(file) => self.put_pictures(field, vec![file], cx),
            Err(e) => self.say_at(field, e.to_string(), cx),
        }
        true
    }

    pub(super) fn pick_pictures(&mut self, cx: &mut Context<Self>) {
        let Some(field) = self.composer.as_ref().map(|c| c.input.clone()) else { return };
        if !self.takes_pictures() {
            return self.say_at(&field, self.pictures_refused(), cx);
        }
        let options = PathPromptOptions { files: true, directories: false, multiple: true, prompt: None };
        let picked = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                this.update(cx, |this, cx| this.put_pictures(&field, paths, cx)).ok();
            }
        })
        .detach();
    }

    fn put_pictures(&mut self, field: &Entity<TextField>, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if !self.takes_pictures() {
            return self.say_at(field, self.pictures_refused(), cx);
        }
        let Some(session) = self.detail_session() else { return };
        let field = field.clone();
        let staged = cx.background_executor().off(move || {
            let store = session.own_pictures()?;
            paths.iter().map(|p| kept_files::stage_picture(&store, p)).collect::<anyhow::Result<Vec<_>>>()
        });
        cx.spawn(async move |this, cx| {
            let staged = staged.await;
            this.update(cx, |this, cx| match staged {
                Ok(hrefs) => this.write_pictures(&field, hrefs, cx),
                Err(e) => this.say_at(&field, format!("{e:#}"), cx),
            })
            .ok();
        })
        .detach();
    }

    fn write_pictures(&mut self, field: &Entity<TextField>, hrefs: Vec<String>, cx: &mut Context<Self>) {
        let Some(open) = self.writer_mut(field) else { return };
        for p in hrefs.iter().filter_map(|h| Pasted::new(h)) {
            let line = format!("![]({})", p.short);
            if !open.pictures.contains(&p) {
                open.pictures.push(p);
            }
            field.update(cx, |f, cx| {
                let (text, at) = (f.text(cx), f.caret(cx));
                let before = if at == 0 || text[..at].ends_with('\n') { "" } else { "\n" };
                let after = if text[at..].starts_with('\n') { "" } else { "\n" };
                f.replace(at..at, &format!("{before}{line}{after}"), cx);
            });
        }
        self.say_at(field, String::new(), cx);
    }

    fn say_at(&mut self, field: &Entity<TextField>, says: String, cx: &mut Context<Self>) {
        if let Some(open) = self.writer_mut(field) {
            open.note = Some(says.into()).filter(|s: &gpui::SharedString| !s.is_empty());
            open.follow = true;
        }
        crate::frames::notify(cx);
    }

    pub(super) fn pasted_row(
        &self,
        c: &Composer,
        t: &Theme,
        code: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let here = c.pasted(cx);
        if here.is_empty() && c.note.is_none() {
            return None;
        }
        let tiles = here.into_iter().enumerate().map(|(ix, p)| {
            let (field, short, file) = (c.input.clone(), p.short.clone(), p.file().to_path_buf());
            let remove = button(("remove-picture", ix), "Remove picture").small();
            let remove = if code { remove.on_code() } else { remove };
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap_1()
                .child(
                    div()
                        .id(("pasted-picture", ix))
                        // glyph: a thumbnail, large enough to tell which picture it is.
                        .w(px(200.))
                        .h(px(120.))
                        .bg(t.surface)
                        .tip("Show the full picture")
                        .rounded_md()
                        .border_1()
                        .border_color(t.border_variant)
                        .overflow_hidden()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.media.open_viewer(vec![file.clone()], file.clone(), cx)
                        }))
                        .child(
                            still(p.file().to_path_buf()).size_full().object_fit(gpui::ObjectFit::Contain),
                        ),
                )
                .child(remove.on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                    field.update(cx, |f, cx| {
                        let text = without(&f.text(cx), &short);
                        let caret = f.caret(cx).min(text.len());
                        f.set_text(&text, cx);
                        f.select(caret..caret, cx);
                    });
                })))
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .children((c.pictured > 0).then(|| div().flex().flex_wrap().gap_2().children(tiles)))
                .children(c.note.clone().map(|says| {
                    let fix = self.files_fix("composer-files", cx);
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .type_size(Size::Small)
                                .child(crate::select::read_ticked(says)),
                        )
                        .children(fix.map(|b| b.when(code, |b| b.on_code())))
                })),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_short_in_the_field_and_whole_everywhere_else() {
        let name = format!("{}.png", "ab12cd34".repeat(8));
        let text = format!("See\n![the list](file:///r/.git/x/attachments/{name})\nand ![](https://h/a.png)");
        let (short, pictures) = shorten(&text);
        assert_eq!(short, "See\n![the list](picture:ab12cd34.png)\nand ![](https://h/a.png)");
        assert_eq!(lengthen(&short, &pictures), text);
        assert_eq!(without(&short, &pictures[0].short), "See\nand ![](https://h/a.png)");
        assert_eq!(without("a ![b](picture:ab12cd34.png) c", &pictures[0].short), "a  c");
        assert_eq!(shorten("![](file:///etc/passwd)").1, []);
    }
}
