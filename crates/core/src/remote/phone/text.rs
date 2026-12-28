use std::ops::Range;

use super::wire::Run;
use crate::highlight::{LineColours, Span};

pub fn runs(text: &str, colors: Option<LineColours<'_>>, changed: &[Range<usize>]) -> Vec<Run> {
    let tokens: &[Span] = match colors {
        Some(l) if l.len == text.len() => l.spans,
        _ => &[],
    };
    let mut cuts = vec![0, text.len()];
    cuts.extend(tokens.iter().flat_map(|s| [s.range().start, s.range().end]));
    cuts.extend(changed.iter().flat_map(|r| [r.start, r.end]));
    cuts.retain(|c| *c <= text.len() && text.is_char_boundary(*c));
    cuts.sort_unstable();
    cuts.dedup();

    let covers = |r: &Range<usize>, a: usize, b: usize| r.start <= a && b <= r.end;
    let mut out: Vec<Run> = Vec::new();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let innermost = tokens.iter().rev().find(|s| covers(&s.range(), a, b));
        let c = innermost.map(|s| s.token().label().to_string());
        let e = changed.iter().any(|r| covers(r, a, b));
        match out.last_mut() {
            Some(last) if last.c == c && last.e == e => last.t.push_str(&text[a..b]),
            _ => out.push(Run { t: text[a..b].to_string(), c, e }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::highlight::{Colours, Token};

    #[test]
    fn a_capture_inside_another_colours_its_own_text() {
        let text = "f(\"x\")";
        let spans = vec![Span::new(0..6, Token::Function), Span::new(2..5, Token::String)];
        let h = Colours::of([(text.len(), spans)]);
        let colours: Vec<_> = runs(text, h.get(0), &[]).into_iter().map(|r| (r.t, r.c)).collect();
        assert_eq!(
            colours,
            [
                ("f(".to_string(), Some("function".to_string())),
                ("\"x\"".to_string(), Some("string".to_string())),
                (")".to_string(), Some("function".to_string())),
            ]
        );
    }
}
