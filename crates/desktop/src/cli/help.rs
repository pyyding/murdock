use super::spec::{Flag, Group, Spec, Takes, called, find, listed, nearest};
use anyhow::{Result, bail};
use murdock_core::brand::{CLI, NAME};
use std::fmt::Write as _;

pub(super) fn help_cmd(args: &super::Args) -> Result<()> {
    let words: Vec<String> = args.words().into_iter().map(String::from).collect();
    match words.split_first() {
        _ if args.on("--json") => println!("{}", serde_json::to_string_pretty(&json())?),
        _ if args.on("--markdown") => print!("{}", markdown()),
        None => print!("{}", overview()),
        Some((name, inside)) => match find(name) {
            Some(spec) => print!("{}", page(&spec.path(inside))),
            None => bail!(super::safe::Misuse(unknown(name))),
        },
    }
    Ok(())
}

pub(super) fn unknown(name: &str) -> String {
    let all = listed().flat_map(|(_, s)| s.names.iter().copied());
    let meant = match name {
        // What other tools for stacks call it.
        "submit" => Some("push"),
        _ => nearest(name, all),
    };
    let meant = meant.map(|n| format!("; did you mean `{CLI} {n}`?")).unwrap_or_default();
    format!("unknown command `{name}`{meant}\n`{CLI} help` lists them all")
}

pub(super) fn overview() -> String {
    let mut out = format!("{CLI} — stacked pull requests, comments and what a change reaches\n\n");
    let _ = writeln!(
        out,
        "With no command it opens {NAME}. `{CLI} COMMAND --help` says the rest of any of these."
    );
    for g in Group::ALL {
        let _ = writeln!(out, "\n{}", g.title());
        for (_, s) in listed().filter(|(of, _)| *of == g) {
            let _ = writeln!(out, "  {:<12} {}", s.name(), s.what);
        }
    }
    let _ = write!(
        out,
        "\nSafety\n  \
         A flag a command does not know, or a word too many, stops it before it runs.\n  \
         A command that reads never writes. A text goes in quotes, and one that starts with - after `--`.\n  \
         What cannot be taken back prints its plan and waits for a yes (--yes=CODE); --dry-run only prints it.\n  \
         Every force push is leased, says what it replaced, and ends with the `{CLI} undo ID` that puts it back.\n  \
         Exit codes: 0 done, 1 failed, 2 called wrongly, 3 waiting for a yes.\n"
    );
    out
}

pub(super) fn page(path: &[&'static Spec]) -> String {
    let spec = path[path.len() - 1];
    let called = called(path);
    let mut out = format!("{called} — {}\n\nUsage\n", spec.what);
    for f in spec.forms {
        let _ = writeln!(out, "  {}", format!("{called} {f}").trim_end());
    }
    if spec.names.len() > 1 && !spec.names.iter().any(|n| n.starts_with('-')) {
        let _ = writeln!(out, "  also: {}", spec.names[1..].join(", "));
    }
    if !spec.subs.is_empty() {
        out.push_str("\nCommands\n");
        for s in spec.subs {
            let _ = writeln!(out, "  {:<18} {}", s.name(), s.what);
        }
        let _ = writeln!(out, "  Each takes --help.");
    }
    if !spec.flags.is_empty() {
        out.push_str("\nFlags\n");
        let wide = spec.flags.iter().map(|f| typed(f).chars().count()).max().unwrap_or(0);
        for f in spec.flags {
            let _ = writeln!(out, "  {:<wide$}  {}", typed(f), f.what);
        }
    }
    let _ = writeln!(out, "\nSafety\n  {}", spec.safety.says());
    if !spec.notes.is_empty() {
        out.push_str("\nNotes\n");
        for n in spec.notes {
            let _ = writeln!(out, "  {n}");
        }
    }
    if !spec.examples.is_empty() {
        out.push_str("\nExamples\n");
        for (line, says) in spec.examples {
            let _ = writeln!(out, "  {CLI} {line}\n      {says}");
        }
    }
    out
}

fn typed(f: &Flag) -> String {
    let mut names = f.names.to_vec();
    names.sort_by_key(|n| n.len() > 2);
    let names = names.join(", ");
    match f.takes {
        Takes::Nothing => names,
        Takes::Value(v) => format!("{names} {v}"),
        Takes::Code => format!("{names}[=CODE]"),
    }
}

// recursion: as deep as `spec.rs` nests its commands, three levels; deep test:
// help_json_on_the_smallest_stack
fn command_json(path: &[&'static Spec]) -> serde_json::Value {
    let s = path[path.len() - 1];
    let called = called(path);
    let subs: Vec<_> = s
        .subs
        .iter()
        .map(|sub| {
            let mut p = path.to_vec();
            p.push(sub);
            command_json(&p)
        })
        .collect();
    serde_json::json!({
        "command": called,
        "aliases": s.names[1..],
        "what": s.what,
        "usage": s.forms.iter().map(|f| format!("{called} {f}").trim_end().to_string()).collect::<Vec<_>>(),
        "flags": s.flags.iter().map(|f| serde_json::json!({
            "names": f.names,
            "takes": match f.takes {
                Takes::Nothing => None,
                Takes::Value(v) => Some(v),
                Takes::Code => Some("=CODE"),
            },
            "what": f.what,
        })).collect::<Vec<_>>(),
        "safety": s.safety.tag(),
        "notes": s.notes,
        "examples": s.examples.iter().map(|(l, w)| serde_json::json!({
            "run": format!("{CLI} {l}"), "what": w,
        })).collect::<Vec<_>>(),
        "commands": subs,
    })
}

pub(super) fn json() -> serde_json::Value {
    let groups: Vec<_> = Group::ALL
        .into_iter()
        .map(|g| {
            let commands: Vec<_> =
                listed().filter(|(of, _)| *of == g).map(|(_, s)| command_json(&[s])).collect();
            serde_json::json!({ "group": g.title(), "commands": commands })
        })
        .collect();
    serde_json::json!({
        "cli": CLI,
        "groups": groups,
        "exit_codes": { "0": "done", "1": "failed", "2": "called wrongly, nothing ran", "3": "waiting for a yes, nothing changed" },
    })
}

pub(super) fn markdown() -> String {
    let mut out = format!(
        "# The `{CLI}` command line\n\n\
         <!-- Written by `{CLI} help --markdown` from crates/desktop/src/cli/spec.rs.\n     \
         Change the table there, then: MURDOCK_BLESS=1 cargo test -p murdock cli:: -->\n\n\
         With no command, `{CLI}` opens the app. Every command and subcommand takes `--help`;\n\
         `{CLI} help --json` is this page for an agent.\n\n\
         ## Safety\n\n\
         What a command does not know stops it before it runs, with exit code 2: a flag, a word too many, one that\n\
         is missing or empty. So a mistyped `--dry-run` is never the real thing.\n\n\
         - **A command that reads never writes**, whatever is added to it. What writes is named by a word of its own:\n  \
           `pr 12 title` prints the title, `pr 12 title edit \"New title\"` writes it.\n\
         - **What starts with `-` is a flag**, never a text or a name. One that is meant goes after `--`, or after `=` as\n  \
           the value of a flag: `pr 12 title edit -- \"--json works\"`, `track --title=\"--json works\"`.\n\
         - **A text is one argument**: put several words in quotes. Where a usage line has `-`, it reads standard input.\n\n\
         Beyond that, each command is one of these:\n\n\
         | Tag | What it means |\n|---|---|\n"
    );
    use super::spec::Safety::*;
    for s in [Reads, Here, Undo, Lease, LeaseOnly, Shown, Asks] {
        let _ = writeln!(out, "| **{}** | {} |", s.tag(), s.says());
    }
    let _ = write!(
        out,
        "\n### Force pushes\n\n\
         Restacking rewrites commits, so a stack is force-pushed as a matter of course. What keeps that safe:\n\n\
         1. **Leased, always.** Origin takes the push only if the branch is where it was when you asked. A teammate's\n   \
         push in between stops it.\n\
         2. **Said.** Every branch it replaced is a line: the old and new commit, how many commits were\n   \
         replaced, and which of them changed rather than only moved.\n\
         3. **Undoable.** The `{CLI} undo ID` it ends with puts origin and your branches back, under a lease of\n   \
         its own. It never takes a teammate's commit off origin. Where the host was told what no push takes\n   \
         back, as by `merge`, undo changes nothing and says what to do by hand. `sync --dry-run` runs the\n   \
         whole sync on a throwaway copy.\n\
         4. **A way out that is not force.** `{CLI} pull` takes a teammate's commits in. `{CLI} push --over BRANCH`\n   \
         replaces them, after showing whose they are.\n\
         5. **Trunk and bases need a person.** Rewriting one takes its name typed at a terminal, or\n   \
         `--rewrite BRANCH`, which an agent passes only after asking.\n\n\
         ### Exit codes\n\n\
         Where what reads the output leaves early, as `| head` does, a command that only reads ends with 141 and no\n\
         word. One that writes does all it was to, writes that down, and ends with its own code. A plan that was not\n\
         read to its end is not agreed to.\n\n\
         | Code | Means |\n|---|---|\n\
         | 0 | Done, or a dry run. A read the host did not answer shows what was last read, and stderr says how old it is |\n\
         | 1 | It failed; stderr says why |\n\
         | 2 | Called wrongly; nothing ran |\n\
         | 3 | The plan was printed and waits for `--yes=CODE`, with the code it was printed with; nothing changed |\n"
    );
    for g in Group::ALL {
        let _ = write!(out, "\n## {}\n\n| Command | | Safety |\n|---|---|---|\n", g.title());
        for (_, s) in listed().filter(|(of, _)| *of == g) {
            let _ = writeln!(out, "| [`{0}`](#{1}) | {2} | {3} |", s.name(), slug(s), s.what, s.safety.tag());
        }
        for (_, s) in listed().filter(|(of, _)| *of == g) {
            let _ = write!(out, "\n### {CLI} {}\n\n{}.\n\n", s.name(), s.what);
            details(&mut out, &[s]);
        }
    }
    out
}

fn slug(s: &Spec) -> String {
    format!("{CLI}-{}", s.name())
}

fn details(out: &mut String, path: &[&'static Spec]) {
    let s = path[path.len() - 1];
    let called = called(path);
    out.push_str("```\n");
    for f in s.forms {
        let _ = writeln!(out, "{}", format!("{called} {f}").trim_end());
    }
    out.push_str("```\n");
    if !s.flags.is_empty() {
        out.push('\n');
        for f in s.flags {
            let _ = writeln!(out, "- `{}` — {}", typed(f), f.what);
        }
    }
    if !s.notes.is_empty() {
        out.push('\n');
        for n in s.notes {
            let _ = writeln!(out, "{n}\n");
        }
        out.pop();
    }
    if !s.examples.is_empty() {
        out.push_str("\n```sh\n");
        for (line, says) in s.examples {
            let _ = writeln!(out, "{CLI} {line}   # {says}");
        }
        out.push_str("```\n");
    }
    if !s.subs.is_empty() {
        out.push_str("\n| | | Safety |\n|---|---|---|\n");
        rows(out, path);
    }
}

// recursion: as deep as `spec.rs` nests its commands, three levels; deep test:
// help_json_on_the_smallest_stack
fn rows(out: &mut String, path: &[&'static Spec]) {
    let cell = |t: &str| t.replace('|', "\\|");
    for sub in path[path.len() - 1].subs {
        let mut p = path.to_vec();
        p.push(sub);
        let name = super::spec::called(&p);
        let forms: Vec<String> =
            sub.forms.iter().map(|f| format!("`{}`", cell(format!("{name} {f}").trim_end()))).collect();
        let _ = writeln!(out, "| {} | {} | {} |", forms.join("<br>"), cell(sub.what), sub.safety.tag());
        rows(out, &p);
    }
}

pub(super) fn completions_cmd(args: &super::Args) -> Result<()> {
    let script = match args.word(0) {
        Some("fish") => format!(
            "complete -c {CLI} -f -a '({CLI} complete (commandline -opc)[2..] -- (commandline -ct) 2>/dev/null)'\n"
        ),
        Some("bash") => format!(
            "_{CLI}() {{\n  local cur=${{COMP_WORDS[COMP_CWORD]}}\n  local IFS=$'\\n'\n  \
             COMPREPLY=($(compgen -W \"$({CLI} complete \"${{COMP_WORDS[@]:1:COMP_CWORD-1}}\" -- \"$cur\" 2>/dev/null | cut -f1)\" -- \"$cur\"))\n}}\n\
             complete -o default -F _{CLI} {CLI}\n"
        ),
        Some("zsh") => format!(
            "#compdef {CLI}\n_{CLI}() {{\n  local -a rows\n  local line\n  \
             while IFS= read -r line; do rows+=(\"${{${{line%%$'\\t'*}}//:/\\\\:}}:${{line#*$'\\t'}}\"); done \\\n    \
             < <({CLI} complete \"${{(@)words[2,CURRENT-1]}}\" -- \"${{words[CURRENT]}}\" 2>/dev/null)\n  \
             _describe '{CLI}' rows || _files\n}}\ncompdef _{CLI} {CLI}\n"
        ),
        _ => bail!("usage: {CLI} completions bash|zsh|fish"),
    };
    print!("{script}");
    Ok(())
}

pub(super) fn complete_cmd(args: &[String]) -> Result<()> {
    let at = args.iter().rposition(|a| a == "--").unwrap_or(args.len());
    let current = args.get(at + 1).map(String::as_str).unwrap_or_default();
    for (word, what) in candidates(&args[..at], current) {
        println!("{word}\t{what}");
    }
    Ok(())
}

pub(super) fn candidates(words: &[String], current: &str) -> Vec<(String, String)> {
    let own = |s: &Spec| (s.name().to_string(), s.what.to_string());
    let mut out: Vec<(String, String)> = Vec::new();
    match words.split_first() {
        None => out.extend(listed().map(|(_, s)| own(s))),
        Some((name, rest)) => {
            let Some(top) = find(name) else { return out };
            let path = top.path(rest);
            let spec = path[path.len() - 1];
            if current.starts_with('-') {
                out.extend(spec.flags.iter().map(|f| (f.names[0].to_string(), f.what.to_string())));
                out.push(("--help".into(), "what it does and takes".into()));
            } else {
                let deep = path.iter().skip(1).map(|s| 1 + usize::from(s.after)).sum::<usize>();
                let past = rest.len().saturating_sub(deep);
                out.extend(spec.subs.iter().filter(|s| past == usize::from(s.after)).map(own));
                if top.name() == "help" && rest.is_empty() {
                    out.extend(listed().map(|(_, s)| own(s)));
                }
                let names_branch = |f: &&str| ["BRANCH", "TARGET", "PARENT"].iter().any(|w| f.contains(w));
                if spec.forms.iter().any(names_branch) {
                    let branches = std::env::current_dir()
                        .ok()
                        .and_then(|d| murdock_core::git::Git::open(&d).ok())
                        .and_then(|g| g.local_branches().ok())
                        .unwrap_or_default();
                    out.extend(branches.into_iter().map(|b| (b, "branch".to_string())));
                }
            }
        }
    }
    out.retain(|(w, _)| w.starts_with(current));
    out
}

#[cfg(test)]
mod deep {
    /// Every command, and every one inside it, read into JSON on the smallest stack.
    #[test]
    fn help_json_on_the_smallest_stack() {
        let specs: Vec<&'static super::Spec> = super::super::spec::TABLE.iter().map(|(_, s)| s).collect();
        murdock_core::work::on_smallest_stack(|| {
            for s in specs {
                let s: &super::Spec = s;
                assert!(super::command_json(&[s]).to_string().contains(s.names[0]));
            }
            assert!(super::json().to_string().len() > 1000);
            assert!(super::markdown().contains("storage set CONNECTION"));
        });
    }
}
