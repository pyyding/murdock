//! Law: a line cut into coloured runs for the phone is, joined, exactly the line; no run is
//! empty and no two neighbours could have been one; and every character has the colour of the
//! innermost token over it and is marked changed when a changed range covers it.
//!
//! Source: `docs/mobile.md`, "The diff": text crosses the wire in pieces and never as offsets.
//! Domain: any text (accents, emoji, tabs, nothing) and any ranges, including ones that overlap,
//! end past the line or start inside a character. The colours are judged where ranges fall
//! between characters; ranges that do not are held to the first half of the law.
//! Reference: one style per character, looked up in the ranges themselves.
//! Production path: `remote::phone::text::runs`, called for every line of `GET /v1/file`.
//! Prove it rejects: `the_check_sees_a_lost_colour`.

mod oracle;

use std::ops::Range;

use murdock_core::highlight::{Colours, Span, Token};
use murdock_core::remote::phone::text::runs;
use murdock_core::remote::phone::wire::Run;
use proptest::prelude::*;

const TOKENS: [Token; 4] = [Token::Keyword, Token::String, Token::Comment, Token::Function];

type Style = (Option<String>, bool);

fn expected(text: &str, tokens: &[(Range<usize>, Token)], changed: &[Range<usize>]) -> Vec<Style> {
    text.char_indices()
        .map(|(at, c)| {
            let over = |r: &Range<usize>| r.start <= at && at + c.len_utf8() <= r.end;
            let token = tokens.iter().rfind(|(r, _)| over(r)).map(|(_, t)| t.label().to_string());
            (token, changed.iter().any(over))
        })
        .collect()
}

fn read_back(out: &[Run]) -> Vec<Style> {
    out.iter().flat_map(|r| r.t.chars().map(|_| (r.c.clone(), r.e))).collect()
}

fn ranges() -> impl Strategy<Value = Vec<(usize, usize, usize)>> {
    prop::collection::vec((0usize..40, 0usize..40, 0usize..4), 0..8)
}

fn text() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop::sample::select(vec!["a", "fn", " ", "\t", "é", "日本", "👩‍👩‍👧", "\"", "ß"]),
        0..14,
    )
    .prop_map(|p| p.concat())
}

fn coloured(len: usize, tokens: &[(Range<usize>, Token)]) -> Colours {
    Colours::of([(len, tokens.iter().map(|(r, t)| Span::new(r.clone(), *t)).collect())])
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn runs_joined_are_the_line(text in text(), raw in ranges(), marks in ranges(), off in 0usize..3) {
        // A `Span` cannot end before it starts; a changed range can.
        let tokens: Vec<_> = raw.iter().map(|(a, b, t)| (*a..*b.max(a), TOKENS[*t])).collect();
        let changed: Vec<_> = marks.iter().map(|(a, b, _)| *a..*b).collect();
        // `off` makes the colours some other line's: they are then not used at all.
        let colors = coloured(text.len() + off, &tokens);
        let out = runs(&text, colors.get(0), &changed);
        prop_assert_eq!(out.iter().map(|r| r.t.as_str()).collect::<String>(), text);
        prop_assert!(out.iter().all(|r| !r.t.is_empty()));
        prop_assert!(out.windows(2).all(|w| (&w[0].c, w[0].e) != (&w[1].c, w[1].e)));
        prop_assert!(off == 0 || out.iter().all(|r| r.c.is_none()), "another line's colours");
    }

    #[test]
    fn every_character_has_its_own_colour(text in text(), raw in ranges(), marks in ranges()) {
        let cuts: Vec<usize> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
        let snap = |(a, b, t): &(usize, usize, usize)| {
            let (a, b) = (cuts[a % cuts.len()], cuts[b % cuts.len()]);
            (a.min(b)..a.max(b), TOKENS[*t])
        };
        let tokens: Vec<_> = raw.iter().map(snap).collect();
        let changed: Vec<_> = marks.iter().map(|m| snap(m).0).collect();
        let want = expected(&text, &tokens, &changed);
        let out = runs(&text, coloured(text.len(), &tokens).get(0), &changed);
        prop_assert_eq!(read_back(&out), want);
    }
}

#[test]
fn the_check_sees_a_lost_colour() {
    let tokens = vec![(0..2, Token::Keyword)];
    assert_ne!(expected("fn", &tokens, &[]), read_back(&runs("fn", None, &[])));
}
