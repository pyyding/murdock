//! Turning an analyser's output into findings.
//!
//! One parser per output shape, not per tool: `biome` reads any Biome-shaped JSON, `lines`
//! reads the `path:line:col: message` that most compilers and linters print, and `semgrep`
//! reads semgrep's JSON. A tool nobody here has met is usually one `--format` flag away from
//! one of these.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::Finding;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// `path:line:col: message` or `path(line,col): message`, which is what `tsc`, `eslint --format unix`, `cargo clippy
    /// --message-format short` and most compilers print.
    #[default]
    Lines,
    /// Biome's `--reporter=json`.
    Biome,
    /// `semgrep --json`.
    Semgrep,
}

impl Format {
    pub fn parse(self, text: &str) -> Result<Vec<Finding>> {
        match self {
            Format::Lines => Ok(lines(text)),
            Format::Biome => biome(text),
            Format::Semgrep => semgrep(text),
        }
    }
}

/// `path:line:col: message` and the several near-misses of it. A line that is not shaped like
/// one is skipped rather than fatal — every compiler prints a summary line too.
fn lines(text: &str) -> Vec<Finding> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let Some((path, at, message)) = between_colons(line).or_else(|| in_brackets(line)) else { continue };
        let message = message.trim();
        if message.is_empty() {
            continue;
        }
        // `error[E0433]: ...` and `error TS2304: ...` put the rule in the message.
        let (severity, rule, message) = split_severity(message);
        out.push(Finding {
            path: path.trim_start_matches("./").to_string(),
            line: at,
            rule,
            message: message.to_string(),
            severity,
        });
    }
    out
}

fn between_colons(line: &str) -> Option<(&str, u32, &str)> {
    let (path, rest) = line.split_once(':')?;
    if path.is_empty() || !rest.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let (number, rest) = rest.split_once(':').unwrap_or((rest, ""));
    // A column is optional; when it is there it is the next number.
    let message = match rest.split_once(':') {
        Some((maybe_col, tail)) if maybe_col.trim().parse::<u32>().is_ok() => tail,
        _ => rest,
    };
    Some((path, number.trim().parse().ok()?, message))
}

/// `path(line,col): message`, which `tsc` prints into a pipe.
fn in_brackets(line: &str) -> Option<(&str, u32, &str)> {
    let (at, message) = line.split_once("): ")?;
    let (path, at) = at.rsplit_once('(')?;
    let (number, col) = at.split_once(',')?;
    col.parse::<u32>().ok()?;
    (!path.is_empty()).then_some((path, number.parse().ok()?, message))
}

/// Pull a leading `error TS2304:` / `warning[E0308]:` / `error:` apart from the message.
fn split_severity(message: &str) -> (String, String, &str) {
    for word in ["error", "warning", "note", "info"] {
        let Some(rest) = message.strip_prefix(word) else { continue };
        let (code, rest) = match rest.trim_start().split_once(':') {
            Some((code, tail)) => (code.trim().trim_matches(['[', ']']).to_string(), tail.trim()),
            None => (String::new(), rest.trim()),
        };
        return (word.to_string(), code, rest);
    }
    (String::new(), String::new(), message)
}

#[derive(Deserialize)]
struct BiomeOut {
    diagnostics: Vec<BiomeDiagnostic>,
}

#[derive(Deserialize)]
struct BiomeDiagnostic {
    #[serde(default)]
    category: String,
    #[serde(default)]
    severity: String,
    #[serde(default)]
    description: String,
    location: BiomeLocation,
}

#[derive(Deserialize)]
struct BiomeLocation {
    path: Option<BiomePath>,
    span: Option<(usize, usize)>,
    #[serde(rename = "sourceCode")]
    source: Option<String>,
}

#[derive(Deserialize)]
struct BiomePath {
    #[serde(default)]
    file: String,
}

fn biome(text: &str) -> Result<Vec<Finding>> {
    let start = text.find('{').context("biome printed no JSON")?;
    let out: BiomeOut =
        serde_json::from_str(&text[start..]).context("biome output is not the JSON this reads")?;
    Ok(out
        .diagnostics
        .into_iter()
        .filter_map(|d| {
            let path = d.location.path.map(|p| p.file).unwrap_or_default();
            if path.is_empty() {
                return None;
            }
            // Biome gives a byte span, not a line. The source it echoes back is what turns one
            // into the other; without it the finding is still real, it just has no line.
            let line = match (&d.location.span, &d.location.source) {
                (Some((at, _)), Some(source)) => {
                    source.as_bytes().iter().take(*at).filter(|b| **b == b'\n').count() as u32 + 1
                }
                _ => 0,
            };
            Some(Finding {
                path,
                line,
                rule: d.category,
                message: d.description.trim().to_string(),
                severity: d.severity,
            })
        })
        .collect())
}

#[derive(Deserialize)]
struct SemgrepOut {
    results: Vec<SemgrepResult>,
}

#[derive(Deserialize)]
struct SemgrepResult {
    #[serde(default)]
    check_id: String,
    #[serde(default)]
    path: String,
    start: SemgrepPos,
    #[serde(default)]
    extra: SemgrepExtra,
}

#[derive(Deserialize)]
struct SemgrepPos {
    #[serde(default)]
    line: u32,
}

#[derive(Deserialize, Default)]
struct SemgrepExtra {
    #[serde(default)]
    message: String,
    #[serde(default)]
    severity: String,
}

fn semgrep(text: &str) -> Result<Vec<Finding>> {
    let start = text.find('{').context("semgrep printed no JSON")?;
    let out: SemgrepOut =
        serde_json::from_str(&text[start..]).context("semgrep output is not the JSON this reads")?;
    Ok(out
        .results
        .into_iter()
        .map(|r| Finding {
            path: r.path.trim_start_matches("./").to_string(),
            line: r.start.line,
            rule: r.check_id,
            message: r.extra.message.trim().to_string(),
            severity: r.extra.severity,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_format_reads_what_compilers_print() {
        let out = concat!(
            "src/a.ts(12,5): error TS2304: Cannot find name 'foo'.\n",
            "packages/lib/b.ts:44:9: warning: unused variable\n",
            "src/c.rs:7:1: error[E0433]: failed to resolve\n",
            "Found 3 errors in 3 files.\n",
        );
        let found = lines(out);
        assert_eq!(found.len(), 3, "{found:?}");
        // What `tsc` prints into a pipe.
        assert_eq!((found[0].path.as_str(), found[0].line), ("src/a.ts", 12));
        assert_eq!((found[0].severity.as_str(), found[0].rule.as_str()), ("error", "TS2304"));
        assert_eq!(found[0].message, "Cannot find name 'foo'.");
        assert_eq!(found[1].path, "packages/lib/b.ts");
        assert_eq!(found[1].line, 44);
        assert_eq!(found[1].severity, "warning");
        assert_eq!(found[1].message, "unused variable");
        assert_eq!(found[2].rule, "E0433", "the code comes out of the message");
        assert_eq!(found[2].message, "failed to resolve");
        let next =
            lines("app/(shop)/[id]/page.tsx(3,1): error TS1005: ';' expected.\nerror TS5058: no such path\n");
        assert_eq!(next.len(), 1, "{next:?}");
        assert_eq!((next[0].path.as_str(), next[0].line), ("app/(shop)/[id]/page.tsx", 3));
    }

    proptest::proptest! {
        #[test]
        fn a_finding_reads_back_in_either_shape_whatever_it_says(
            path in proptest::sample::select(vec!["a.ts", "src/a b.py", "app/(shop)/[id]/page.tsx", "x(1,2)/a.rs"]),
            line in 1u32..999,
            shape in 0..3,
            words in proptest::collection::vec(
                proptest::sample::select(vec!["foo(1,2): bad", "a", "12", ":", "7:1:", "(3,4)", "): "]), 1..5),
        ) {
            let message = format!("no {}", words.join(" "));
            let message = message.trim();
            let out = match shape {
                0 => format!("{path}:{line}:5: {message}"),
                1 => format!("{path}:{line}: {message}"),
                _ => format!("{path}({line},5): {message}"),
            };
            let found = lines(&out);
            proptest::prop_assert_eq!(found.len(), 1, "{}", out);
            let got = (found[0].path.as_str(), found[0].line, found[0].message.as_str());
            proptest::prop_assert_eq!(got, (path, line, message));
        }
    }

    #[test]
    fn a_findings_identity_ignores_the_line_it_moved_to() {
        let at = |line| Finding {
            path: "a.ts".into(),
            line,
            rule: "lint/x".into(),
            message: "no ternary".into(),
            severity: "warning".into(),
        };
        assert_eq!(at(10).identity(), at(400).identity(), "a warning that moved is not a new one");
        let other = Finding { message: "no else".into(), ..at(10) };
        assert_ne!(at(10).identity(), other.identity());
    }

    #[test]
    fn biome_turns_a_byte_span_into_a_line() {
        let out = r#"{"diagnostics":[{"category":"lint/style/noTernary","severity":"warning",
          "description":"Unexpected ternary operator.",
          "location":{"path":{"file":"packages/lib/getIP.ts"},"span":[20,25],
          "sourceCode":"line one\nline two\nline three and the span is in it\n"}}]}"#;
        let found = biome(out).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, "packages/lib/getIP.ts");
        assert_eq!(found[0].line, 3, "byte 20 is on the third line");
        assert_eq!(found[0].rule, "lint/style/noTernary");
    }

    #[test]
    fn output_that_is_not_the_shape_promised_is_an_error_not_an_empty_report() {
        // The difference matters: an empty report says "your change broke nothing".
        assert!(biome("command not found").is_err());
        assert!(semgrep("Traceback (most recent call last):").is_err());
        assert!(Format::Lines.parse("command not found").unwrap().is_empty());
    }
}
