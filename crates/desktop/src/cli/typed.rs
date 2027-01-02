use anyhow::{Context as _, Result};
use murdock_core::session::pull_request_number;

use super::safe::{Misuse, is_code};
use super::spec::{Safety, Spec, Takes, called, nearest};

/// What was typed after a command, its words and its flags apart, so that neither is taken for the other.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Args {
    words: Vec<String>,
    flags: Vec<(&'static str, Option<String>)>,
}

impl Args {
    pub fn on(&self, flag: &str) -> bool {
        self.flags.iter().any(|(name, _)| *name == flag)
    }

    pub fn vals<'a>(&'a self, flag: &'a str) -> impl Iterator<Item = &'a str> {
        self.flags.iter().filter(move |(name, _)| *name == flag).filter_map(|(_, value)| value.as_deref())
    }

    pub fn val(&self, flag: &str) -> Option<&str> {
        self.flags.iter().find(|(name, _)| *name == flag)?.1.as_deref()
    }

    pub fn words(&self) -> Vec<&str> {
        self.words.iter().map(String::as_str).collect()
    }

    pub fn word(&self, at: usize) -> Option<&str> {
        self.words.get(at).map(String::as_str)
    }

    pub fn has_flags(&self) -> bool {
        !self.flags.is_empty()
    }

    /// Whether `flag` was typed and nothing beside it.
    pub fn is_only(&self, flag: &str) -> bool {
        self.words.is_empty() && self.on(flag) && self.flags.iter().all(|(name, _)| *name == flag)
    }

    /// A word that every form of the command has.
    pub fn need(&self, at: usize) -> Result<&str> {
        self.word(at).with_context(|| Misuse("a word is missing\nnothing was run".into()))
    }

    /// What follows the first word, where that is a subcommand's name.
    pub fn rest(&self) -> Args {
        Args { words: self.words.iter().skip(1).cloned().collect(), flags: self.flags.clone() }
    }

    pub fn without(&self, flag: &str) -> Args {
        let flags = self.flags.iter().filter(|(name, _)| *name != flag).cloned().collect();
        Args { words: self.words.clone(), flags }
    }
}

/// A text as it was typed, or from standard input for `-`.
pub(super) fn text(typed: &str) -> Result<String> {
    match typed {
        "-" => some_text(std::io::read_to_string(std::io::stdin()).context("reading stdin")?),
        typed => some_text(typed.to_string()),
    }
}

/// A text from a file, or from standard input for `-`.
pub(super) fn text_in(file: &str) -> Result<String> {
    match file {
        "-" => text(file),
        path => some_text(std::fs::read_to_string(path).with_context(|| format!("reading {path}"))?),
    }
}

pub(super) fn some_text(text: String) -> Result<String> {
    match text.trim() {
        "" => Err(Misuse("there is no text in it\nnothing was changed".into()).into()),
        text => Ok(text.to_string()),
    }
}

/// One place of a usage line: what may stand there.
#[derive(Debug, PartialEq)]
pub(super) struct Slot {
    any: Vec<Atom>,
    optional: bool,
    many: bool,
}

#[derive(Debug, PartialEq)]
enum Atom {
    Flag(&'static str),
    Word(&'static str),
}

/// A usage line read as the rule it is: `[X]` may be left out, `X|Y` is one of them, `X…` is one or more,
/// CAPITALS are the caller's, and any other word is itself.
pub(super) fn slots(spec: &Spec, form: &'static str) -> Result<Vec<Slot>, String> {
    let mut out: Vec<Slot> = Vec::new();
    let mut left = form.trim_start();
    while !left.is_empty() {
        let wrong = |what: &str| format!("`{form}`: {what}");
        if let Some(rest) = left.strip_prefix('…') {
            out.last_mut().ok_or_else(|| wrong("… after nothing"))?.many = true;
            left = rest.trim_start();
            continue;
        }
        let inside = left.strip_prefix('[');
        left = inside.unwrap_or(left);
        let mut slot = Slot { any: Vec::new(), optional: inside.is_some(), many: false };
        loop {
            let (atom, rest) = atom(spec, left).map_err(|e| wrong(&e))?;
            slot.any.push(atom);
            left = rest;
            if inside.is_some() {
                left = left.trim_start();
            }
            if let Some(rest) = left.strip_prefix('…') {
                slot.many = true;
                left = rest;
            }
            match left.strip_prefix('|') {
                Some(rest) => left = rest.trim_start(),
                None => break,
            }
        }
        if inside.is_some() {
            left = left.strip_prefix(']').ok_or_else(|| wrong("one [ holds one thing, or several with |"))?;
        }
        out.push(slot);
        left = left.trim_start();
    }
    Ok(out)
}

fn atom(spec: &Spec, left: &'static str) -> Result<(Atom, &'static str), String> {
    let flag = left.starts_with('-') && left[1..].starts_with(|c: char| c == '-' || c.is_alphabetic());
    if flag {
        let end = left.find(|c: char| c != '-' && !c.is_alphanumeric()).unwrap_or(left.len());
        let (name, rest) = left.split_at(end);
        let flag = spec.flag(name).ok_or_else(|| format!("{name} is no flag of it"))?;
        let rest = match flag.takes {
            Takes::Value(v) => {
                rest.trim_start().strip_prefix(v).ok_or_else(|| format!("{name} takes {v}, not this"))?
            }
            Takes::Nothing | Takes::Code => rest,
        };
        return Ok((Atom::Flag(flag.names[0]), rest));
    }
    let mut deep = 0;
    let end = left.find(|c: char| {
        deep += i32::from(c == '[');
        let ends = deep == 0 && (c.is_whitespace() || "|]…".contains(c));
        deep -= i32::from(c == ']');
        ends
    });
    match left.split_at(end.unwrap_or(left.len())) {
        ("", _) => Err("a word is missing".into()),
        (word, rest) => Ok((Atom::Word(word), rest)),
    }
}

/// Whether `typed` can be what a usage line calls `name`.
fn fits(name: &str, typed: &str) -> bool {
    match name {
        "PR" => pull_request_number(typed.strip_prefix('#').unwrap_or(typed)).is_some(),
        "N" => typed.parse::<u64>().is_ok(),
        "HEAD" => (12..=64).contains(&typed.len()) && typed.bytes().all(|b| b.is_ascii_hexdigit()),
        "KEY" => typed.split_once('-').is_some_and(|(_, n)| n.parse::<u64>().is_ok()),
        _ if name.starts_with(|c: char| c.is_ascii_uppercase()) => typed != "-",
        _ => name == typed,
    }
}

fn is_form(slots: &[Slot], own: &[&str], args: &Args, words: &[String]) -> bool {
    let flags = || {
        slots.iter().flat_map(|s| &s.any).filter_map(|a| if let Atom::Flag(f) = a { Some(*f) } else { None })
    };
    let known = args.flags.iter().all(|(name, _)| flags().any(|f| f == *name) || !own.contains(name));
    // Each count of words that the places so far can have taken.
    let mut taken = vec![false; words.len() + 1];
    taken[0] = true;
    for slot in slots {
        let given = slot.any.iter().filter(|a| matches!(a, Atom::Flag(f) if args.on(f))).count();
        match given {
            0 => {}
            1 => continue,
            _ => return false,
        }
        let fit = |word: &String| slot.any.iter().any(|a| matches!(a, Atom::Word(w) if fits(w, word)));
        let mut next = if slot.optional { taken.clone() } else { vec![false; taken.len()] };
        for (at, word) in words.iter().enumerate() {
            if fit(word) && (taken[at] || (slot.many && next[at])) {
                next[at + 1] = true;
            }
        }
        taken = next;
    }
    known && taken[words.len()]
}

/// What was typed, and the codes of plans among it. Whatever is no form of the command is refused here, before
/// the command reads or writes anything.
pub(super) fn checked(path: &[&'static Spec], typed: &[String]) -> Result<(Args, Vec<String>), String> {
    let spec = path[path.len() - 1];
    let (mut args, mut codes) = (Args::default(), Vec::new());
    let mut it = typed.iter().peekable();
    while let Some(a) = it.next() {
        if a == "--" {
            args.words.extend(it.by_ref().cloned());
            break;
        }
        if !a.starts_with('-') || a == "-" {
            args.words.push(a.clone());
            continue;
        }
        let (name, given) = match a.split_once('=') {
            Some((n, v)) if n.starts_with("--") || n == "-y" => (n, Some(v)),
            _ => (a.as_str(), None),
        };
        let Some(flag) = spec.flag(name) else { return Err(no_flag(path, name)) };
        let long = flag.names.iter().find(|n| n.starts_with("--")).unwrap_or(&flag.names[0]);
        let value = match (flag.takes, given) {
            (Takes::Nothing, None) => None,
            (Takes::Nothing, Some(_)) => return Err(format!("{name} takes no value\nnothing was run")),
            (Takes::Code, None) => {
                if let Some(code) = it.peek().filter(|n| is_code(n)) {
                    return Err(format!(
                        "write the code of a plan as --yes={code}, not {name} {code}\nnothing was run"
                    ));
                }
                None
            }
            (Takes::Code, Some(code)) if is_code(code) => {
                // Kept among the flags until the form is known: it is a yes to its own plan alone.
                codes.push(code.to_string());
                Some(code.to_string())
            }
            (Takes::Code, Some(code)) => {
                return Err(format!(
                    "{code} is not the code of a plan\nnothing was run. {} prints one",
                    called(path)
                ));
            }
            (Takes::Value(v), given) => {
                let Some(value) = given.or_else(|| it.next().map(String::as_str)) else {
                    return Err(format!(
                        "{name} needs {v}\nnothing was run. `{} --help` says more",
                        called(path)
                    ));
                };
                if value.trim().is_empty() {
                    return Err(format!("{name} is empty, and needs {v}\nnothing was run"));
                }
                if given.is_none() && value.starts_with('-') && (value != "-" || !v.ends_with("|-")) {
                    return Err(format!(
                        "{name} needs {v}, and {value} is none\nnothing was run. If you mean it, write {long}={value}"
                    ));
                }
                if ["N", "PR", "HEAD"].contains(&v) && !fits(v, value) {
                    let what = match v {
                        "HEAD" => "at least 12 characters of the commit",
                        _ => "a number",
                    };
                    return Err(format!("{name} needs {v}, {what}\nnothing was run"));
                }
                Some(value.to_string())
            }
        };
        args.flags.push((flag.names[0], value));
    }
    if args.words.iter().any(|w| w.trim().is_empty()) {
        return Err(refused(path, "a word is empty"));
    }
    let meant = path[0].path(&args.words);
    if called(&meant) != called(path) {
        let command = called(&meant);
        return Err(format!(
            "`{command}` is a command of its own, not a name: write it before any flag\nnothing was run"
        ));
    }
    let forms: Vec<Vec<Slot>> = spec.forms.iter().map(|f| slots(spec, f)).collect::<Result<_, _>>()?;
    let all = || forms.iter().flatten();
    let own: Vec<&str> = all()
        .flat_map(|s| &s.any)
        .filter_map(|a| if let Atom::Flag(f) = a { Some(*f) } else { None })
        .collect();
    for (at, (name, value)) in args.flags.iter().enumerate() {
        let many = all().any(|s| s.many && s.any.contains(&Atom::Flag(name)));
        if value.is_some() && *name != "--yes" && !many && args.flags[..at].iter().any(|(n, _)| n == name) {
            return Err(refused(path, &format!("{name} is there twice")));
        }
    }
    let words = &args.words[path[1..].iter().map(|s| 1 + usize::from(s.after)).sum()..];
    if forms.iter().any(|f| is_form(f, &own, &args, words)) {
        args.flags.retain(|(name, value)| *name != "--yes" || value.is_none());
        return Ok((args, codes));
    }
    let takes = |s: &Slot| s.any.iter().any(|a| matches!(a, Atom::Word(_)));
    let most = |f: &Vec<Slot>| match f.iter().any(|s| s.many && takes(s)) {
        true => usize::MAX,
        false => f.iter().filter(|s| takes(s)).count(),
    };
    let least = |f: &Vec<Slot>| {
        f.iter().filter(|s| !s.optional && s.any.iter().all(|a| matches!(a, Atom::Word(_)))).count()
    };
    let (most, least) = (forms.iter().map(most).max(), forms.iter().map(least).min());
    // The words are not said back: one may be a token.
    let why = match words.len() {
        n if most.is_some_and(|most| n > most) => {
            let more = n - most.unwrap_or(0);
            format!("{} has {more} word{} too many", called(path), murdock_core::text::plural(more))
        }
        n if least.is_some_and(|least| n < least) => format!("{} is not all there", called(path)),
        _ => format!("{} does not go like that", called(path)),
    };
    let meant = words.first().and_then(|w| {
        let subs = spec.listed().filter(|s| !s.after);
        nearest(w, subs.flat_map(|s| s.names.iter().copied()))
    });
    let meant = meant.map(|n| format!("; did you mean `{} {n}`?", called(path))).unwrap_or_default();
    Err(refused(path, &format!("{why}{meant}")))
}

fn no_flag(path: &[&'static Spec], name: &str) -> String {
    let spec = path[path.len() - 1];
    let called = called(path);
    let bare = name.trim_start_matches('-');
    if name == "--json" && spec.safety == Safety::Reads && !spec.subs.iter().any(|s| s.flag(name).is_some()) {
        return refused(path, &format!("{called} has no JSON: run it without --json"));
    }
    if spec.subs.iter().any(|s| !s.after && (s.names.contains(&bare) || s.flag(name).is_some())) {
        return refused(path, &format!("{called} has no flag {name}"));
    }
    let known = spec.flags.iter().flat_map(|f| f.names.iter().copied());
    let meant = nearest(name, known).map(|n| format!("; did you mean {n}?")).unwrap_or_default();
    let quoted = match spec.forms.iter().any(|f| f.contains("TEXT")) {
        true => format!(". Text that starts with - goes last, after --: {called} … -- \"{name} …\""),
        false => String::new(),
    };
    format!("{called} has no flag {name}{meant}\nnothing was run. `{called} --help` lists its flags{quoted}")
}

/// Commands inside one that are written out where it is refused. More than these are in its `--help`.
const FEW: usize = 6;

fn refused(path: &[&'static Spec], why: &str) -> String {
    let spec = path[path.len() - 1];
    let name = called(path);
    let mut out = format!("{why}\nnothing was run. It goes:");
    let mut line = |name: &str, form: &str| {
        out.push_str("\n  ");
        out.push_str(format!("{name} {form}").trim_end());
    };
    spec.forms.iter().for_each(|f| line(&name, f));
    if spec.listed().count() <= FEW {
        for sub in spec.listed() {
            let mut path = path.to_vec();
            path.push(sub);
            let name = called(&path);
            sub.forms.iter().for_each(|f| line(&name, f));
        }
    } else {
        out.push_str(&format!("\n`{name} --help` lists its commands"));
    }
    if spec.forms.iter().chain(spec.subs.iter().flat_map(|s| s.forms)).any(|f| f.contains("TEXT")) {
        out.push_str("\nA text of several words goes in quotes.");
    }
    out
}

/// Laws over the whole command table, so that a new command holds them too. `docs/cli.md` says them to people.
#[cfg(test)]
mod laws {
    use super::super::spec::{Safety, Spec, TABLE, called};
    use super::*;

    fn every(f: &mut dyn FnMut(&[&'static Spec])) {
        let mut paths: Vec<Vec<&'static Spec>> = TABLE.iter().map(|(_, s)| vec![s]).collect();
        while let Some(path) = paths.pop() {
            f(&path);
            paths.extend(path[path.len() - 1].subs.iter().map(|sub| [&path[..], &[sub]].concat()));
        }
    }

    fn sample(name: &str) -> &str {
        match name {
            "PR" => "12",
            "N" => "3",
            "KEY" => "PAY-1",
            "HEAD" => "3f9c2ab41d07",
            _ if name.starts_with(|c: char| c.is_ascii_uppercase()) => "some-word",
            _ => name,
        }
    }

    /// One way to type a command: its path, then what each place of a usage line takes, the `pick`th thing it may.
    struct Typed {
        inside: usize,
        all: Vec<String>,
        /// Where a word of the caller's stands, and whether `-` is one there.
        words: Vec<(usize, bool)>,
        values: Vec<(usize, &'static str)>,
    }

    fn typed(path: &[&'static Spec], form: &'static str, pick: usize, all: bool) -> Typed {
        let spec = path[path.len() - 1];
        let mut out = Typed { inside: 0, all: Vec::new(), words: Vec::new(), values: Vec::new() };
        for sub in &path[1..] {
            out.all.extend(sub.after.then(|| "12".to_string()));
            out.all.push(sub.name().into());
        }
        out.inside = out.all.len();
        for slot in slots(spec, form).unwrap().iter().filter(|s| all || !s.optional) {
            match slot.any[pick % slot.any.len()] {
                Atom::Word(w) => {
                    out.words.push((out.all.len(), slot.any.contains(&Atom::Word("-"))));
                    out.all.push(sample(w).into());
                }
                Atom::Flag(f) => {
                    out.all.push(f.into());
                    if let Takes::Value(v) = spec.flag(f).unwrap().takes {
                        out.values.push((out.all.len(), v));
                        out.all.push(sample(v.split('|').next().unwrap()).into());
                    }
                }
            }
        }
        out
    }

    fn run(path: &[&'static Spec], all: &[String]) -> Result<Args, String> {
        checked(&path[0].path(all), all).map(|(args, _)| args)
    }

    /// Each way to type each form of each command that is no list of others.
    fn each_way(f: &mut dyn FnMut(&[&'static Spec], &Typed, &str)) {
        every(&mut |path| {
            for form in path[path.len() - 1].forms.iter().filter(|f| !f.starts_with("COMMAND")) {
                for (pick, all) in (0..4).flat_map(|p| [(p, false), (p, true)]) {
                    let way = typed(path, form, pick, all);
                    f(path, &way, &format!("{} {}", path[0].name(), way.all.join(" ")));
                }
            }
        });
    }

    fn refused(path: &[&'static Spec], all: &[String]) {
        let said = run(path, all).expect_err(&format!("{} {all:?} runs", path[0].name()));
        assert!(said.contains("nothing was run"), "{said}");
    }

    #[test]
    fn a_usage_line_is_what_the_command_takes() {
        let mut n = 0;
        each_way(&mut |path, way, line| {
            // `threads reply …` stands in the page of `threads`, and is the command inside it.
            let own = path[0].path(&way.all).len() == path.len();
            if own {
                run(path, &way.all).unwrap_or_else(|e| panic!("{line}: {e}"));
                n += 1;
            }
        });
        assert!(n > 500, "{n}");
    }

    #[test]
    fn what_starts_with_a_dash_is_a_flag_or_stops() {
        each_way(&mut |path, way, _| {
            let spec = path[path.len() - 1];
            for flag in ["--json", "--dry-run", "-n", "--yes", "--made-up", "-x", "---"] {
                if spec.flag(flag).is_some() {
                    continue;
                }
                for at in way.inside..=way.all.len() {
                    let mut all = way.all.clone();
                    all.insert(at, flag.into());
                    refused(path, &all);
                }
            }
        });
    }

    #[test]
    fn no_flag_s_value_is_the_next_flag_unless_it_is_said_so() {
        each_way(&mut |path, way, line| {
            for (at, v) in &way.values {
                for (flag, says) in [("--json", true), ("-y", true), ("-", !v.ends_with("|-")), ("", true)] {
                    let mut all = way.all.clone();
                    all[*at] = flag.into();
                    if says {
                        refused(path, &all);
                    } else if path[0].path(&way.all).len() == path.len() {
                        run(path, &all).unwrap_or_else(|e| panic!("{line}: {e}"));
                    }
                }
                if !["N", "PR", "HEAD"].contains(v) && way.all[*at - 1].starts_with("--") {
                    let mut all = way.all.clone();
                    all.remove(*at);
                    all[*at - 1] += "=--json";
                    if path[0].path(&way.all).len() == path.len() {
                        let args = run(path, &all).unwrap_or_else(|e| panic!("{all:?}: {e}"));
                        assert!(args.flags.iter().any(|(_, v)| v.as_deref() == Some("--json")));
                        let flags = way.all.iter().filter(|w| w.starts_with('-') && *w != "-").count();
                        assert_eq!(args.flags.len(), flags, "{all:?}");
                    }
                }
            }
        });
    }

    #[test]
    fn an_empty_word_and_a_lone_dash_are_no_name() {
        each_way(&mut |path, way, _| {
            for (at, dash) in &way.words {
                for typed in ["", " ", "-"].into_iter().filter(|t| *t != "-" || !dash) {
                    let mut all = way.all.clone();
                    all[*at] = typed.into();
                    refused(path, &all);
                }
            }
        });
    }

    #[test]
    fn a_word_too_many_stops() {
        every(&mut |path| {
            let spec = path[path.len() - 1];
            let forms: Vec<_> = spec.forms.iter().map(|f| slots(spec, f).unwrap()).collect();
            let words = |s: &&Slot| s.any.iter().any(|a| matches!(a, Atom::Word(_)));
            if forms.iter().flatten().filter(words).any(|s| s.many) {
                return;
            }
            let most = forms.iter().map(|f| f.iter().filter(words).count()).max().unwrap();
            let mut all = typed(path, "", 0, false).all;
            all.extend((0..=most).map(|_| "12".to_string()));
            refused(path, &all);
        });
    }

    #[test]
    fn a_word_after_two_dashes_is_text_and_never_a_command() {
        let find = |line: &[&str]| {
            let all: Vec<String> = line[1..].iter().map(|w| w.to_string()).collect();
            run(&[super::super::spec::find(line[0]).unwrap()], &all)
        };
        let args = find(&["pr", "12", "title", "edit", "--", "--json"]).unwrap();
        assert_eq!((args.words(), args.has_flags()), (vec!["12", "title", "edit", "--json"], false));
        for line in [
            &["pr", "12", "--", "title"][..],
            &["pr", "--json", "12", "title"],
            &["pr", "--", "12", "title", "edit", "New"],
            &["repos", "--", "hide", "api"],
            &["merge", "--yes", "setup"],
        ] {
            find(line).unwrap_err();
        }
    }

    /// Only a command inside it can write, and each of those is named by a word of its own.
    #[test]
    fn a_reading_command_stays_one_whatever_follows_it() {
        every(&mut |path| {
            let spec = path[path.len() - 1];
            if spec.safety != Safety::Reads {
                return;
            }
            for flag in spec.flags {
                assert!(!["--yes", "--dry-run"].contains(&flag.names[0]), "{} asks nothing", called(path));
            }
            let start = typed(path, "", 0, false).all;
            let not_a_command = ["Words", "--yes", "--file", "--to", "add-x", "--", "-", ""];
            for (a, b) in not_a_command.iter().flat_map(|a| not_a_command.map(|b| (*a, b))) {
                let all: Vec<String> = [&start[..], &[a.to_string(), b.to_string()]].concat();
                assert_eq!(called(&path[0].path(&all)), called(path), "{all:?}");
            }
        });
    }

    #[test]
    fn json_is_given_or_said_not_to_be() {
        every(&mut |path| {
            let spec = path[path.len() - 1];
            let form = spec.forms[0];
            if spec.safety != Safety::Reads || form.starts_with("COMMAND") {
                return;
            }
            let mut all = typed(path, form, 0, false).all;
            all.push("--json".into());
            if let Err(said) = run(path, &all) {
                assert!(said.contains("--json") && said.contains(&called(path)), "{said}");
            }
        });
    }

    #[test]
    fn the_refusal_names_what_was_meant_and_says_no_word_back() {
        let says = |line: &str| {
            let all: Vec<String> = line.split_whitespace().map(String::from).collect();
            run(&[super::super::spec::find(&all[0]).unwrap()], &all[1..]).unwrap_err()
        };
        for (line, names) in [
            ("pr 12 title New", "murdock pr PR title edit TEXT|-"),
            ("pr 12 description --file d.md", "murdock pr PR description edit --file FILE|-"),
            ("merge setup --on", "murdock merge setup edit --on|--off"),
            ("issues PAY-1 --to Done", "murdock issues move KEY… --to STATUS"),
            ("reach label HEAD --gap a b c", "murdock reach label gap LABEL PATH WHY"),
            ("diff 12 --json", "murdock diff has no JSON"),
            ("track --title --json", "--title=--json"),
            ("create x -m --yes", "--message=--yes"),
            ("theme sett dark", "did you mean `murdock theme set`?"),
            ("threads reply 1 2 --json", "after --"),
        ] {
            let said = says(line);
            assert!(said.contains(names), "{line}: {said}");
        }
        for line in ["auth add github ghp_x", "auth add ghp_x", "auth add github --token=ghp_x"] {
            assert!(!says(line).contains("ghp_x"), "{line}: {}", says(line));
        }
    }
}
