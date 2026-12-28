use anyhow::{Result, bail};

use crate::brand::{ID, NAME};

pub const SAID: &str = "3 sentences";

fn open() -> String {
    format!("<!-- {ID}:pointer -->")
}

fn close() -> String {
    format!("<!-- /{ID}:pointer -->")
}

pub fn block(cli: &str) -> String {
    format!(
        "{}\nBefore you change files in a git repository, run `{cli} rules` and follow what it prints: it says when to \
         branch, commit and push. If that command is missing, carry on without it. Asked to clear {NAME} out, run \
         `{cli} setup clear` and show its plan.\n{}",
        open(),
        close()
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At {
    End,
    Top,
}

fn ending(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

fn found(text: &str) -> Result<Vec<std::ops::Range<usize>>> {
    let (open, close) = (open(), close());
    let mut out = Vec::new();
    let mut at = 0;
    loop {
        let (start, end) = (text[at..].find(&open), text[at..].find(&close));
        match (start, end) {
            (None, None) => return Ok(out),
            (Some(s), Some(e)) if s < e && !text[at + s + open.len()..at + e].contains(&open) => {
                out.push(at + s..at + e + close.len());
                at += e + close.len();
            }
            _ => bail!("its {open} and {close} marks are not in pairs"),
        }
    }
}

pub fn has(text: &str) -> bool {
    found(text).is_ok_and(|f| !f.is_empty())
}

pub fn command(text: &str) -> Option<String> {
    let at = found(text).ok()?.into_iter().next()?;
    let said = &text[at];
    let rest = said.split_once("run `")?.1;
    Some(rest.split_once(" rules`")?.0.to_string())
}

pub fn stale(text: &str) -> bool {
    let Ok(all) = found(text) else { return true };
    let Some(first) = all.first() else { return false };
    let Some(cli) = command(text) else { return true };
    let gone = cli.starts_with(['/', '\'']) && !std::path::Path::new(cli.trim_matches('\'')).exists();
    gone || all.len() > 1 || text[first.clone()].replace("\r\n", "\n") != block(&cli)
}

pub fn put(text: &str, cli: &str, at: At) -> Result<String> {
    let eol = ending(text);
    let block = block(cli).replace('\n', eol);
    let mut all = found(text)?.into_iter();
    if let Some(first) = all.next() {
        let mut out = text.to_string();
        for extra in all.collect::<Vec<_>>().into_iter().rev() {
            out = cut(&out, extra);
        }
        out.replace_range(first, &block);
        return Ok(out);
    }
    if text.is_empty() {
        return Ok(format!("{block}{eol}"));
    }
    let ix = match at {
        At::End => text.len(),
        At::Top => {
            let mut ix = 0;
            let heading = text.split_inclusive('\n').find_map(|l| {
                ix += l.len();
                (l.starts_with('#') && l.ends_with('\n')).then_some(ix)
            });
            heading.unwrap_or(0)
        }
    };
    Ok(format!("{}{eol}{block}{eol}{}", &text[..ix], &text[ix..]))
}

pub fn take(text: &str) -> Result<String> {
    Ok(found(text)?.into_iter().rev().fold(text.to_string(), |t, at| cut(&t, at)))
}

fn cut(text: &str, at: std::ops::Range<usize>) -> String {
    let (before, after) = (&text[..at.start], &text[at.end..]);
    let after = after.strip_prefix("\r\n").or_else(|| after.strip_prefix('\n')).unwrap_or(after);
    let less = before.strip_suffix('\n').map_or(before, |b| b.strip_suffix('\r').unwrap_or(b));
    let joins = !less.is_empty() && !less.ends_with('\n') && !after.is_empty();
    format!("{}{after}", if joins { before } else { less })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_what_it_was_when_the_lines_go() {
        let texts = ["", "Mine", "Mine\n", "# T\n\nMine\n", "# T\r\nMine\r\n", "\n\n", "no heading\nat all"];
        for text in texts {
            for at in [At::End, At::Top] {
                let with = put(text, "x", at).unwrap();
                assert!(has(&with) && !stale(&with), "{with:?}");
                assert_eq!(put(&with, "x", at).unwrap(), with, "twice is once");
                assert_eq!(take(&with).unwrap(), text, "{with:?}");
                let edited = format!("Above\n{with}Below\n");
                let end = if at == At::Top || text.is_empty() || text.ends_with('\n') { "" } else { "\n" };
                assert_eq!(take(&edited).unwrap(), format!("Above\n{text}{end}Below\n"));
            }
        }
    }

    #[test]
    fn what_is_between_two_blocks_stays() {
        let two = format!("a\n{}\nmine\n{}\nb\n", block("x"), block("y"));
        assert!(stale(&two));
        assert_eq!(put(&two, "x", At::End).unwrap(), format!("a\n{}\nmine\nb\n", block("x")));
    }

    #[test]
    fn marks_out_of_order_are_left_alone() {
        for text in [
            format!("{} a", open()),
            format!("{} {}", close(), open()),
            format!("{0} {0} {1}", open(), close()),
        ] {
            assert!(put(&text, "x", At::End).is_err() && take(&text).is_err() && stale(&text));
        }
    }

    #[test]
    fn lines_of_another_version_or_a_program_that_is_gone_are_stale() {
        assert!(stale(&block("x").replace("carry on", "go on")));
        assert!(stale(&block("/gone/x")));
        assert_eq!(command(&block("x")).as_deref(), Some("x"));
    }
}
