const LEAD: &str = "files unchanged from ";
const TAIL: &str = ", whose builds passed";

pub fn marker(skip: &str, built: &str) -> String {
    format!("{skip} {LEAD}{}{TAIL}", crate::git::twelve(built))
}

fn names(paragraph: &str) -> Option<&str> {
    let p = paragraph.trim();
    if p.contains('\n') || !p.starts_with('[') || !p.ends_with(TAIL) {
        return None;
    }
    let (_, after) = p.split_once(&format!("] {LEAD}"))?;
    let sha = after.strip_suffix(TAIL)?;
    (!sha.is_empty() && sha.chars().all(|c| c.is_ascii_hexdigit())).then_some(sha)
}

fn paragraphs(message: &str) -> Vec<&str> {
    message.trim_end().split("\n\n").collect()
}

pub fn strip(message: &str) -> String {
    let kept: Vec<&str> = paragraphs(message).into_iter().filter(|p| names(p).is_none()).collect();
    kept.join("\n\n")
}

pub fn with(message: &str, marker: &str) -> String {
    let kept = strip(message);
    let mut parts: Vec<&str> = kept.split("\n\n").collect();
    // Bitbucket reads `[skip ci]` only in a message's first 200 characters.
    parts.insert(1, marker);
    parts.join("\n\n")
}

pub fn carried(message: &str) -> Option<String> {
    paragraphs(message).into_iter().find_map(names).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_goes_under_the_subject_and_comes_out_again() {
        let m = marker("[skip ci]", "0123456789abcdef0123");
        assert_eq!(m, "[skip ci] files unchanged from 0123456789ab, whose builds passed");
        let said = with("Subject\n\nBody line\n", &m);
        assert_eq!(said, format!("Subject\n\n{m}\n\nBody line"));
        assert_eq!(carried(&said).as_deref(), Some("0123456789ab"));
        assert_eq!(strip(&said), "Subject\n\nBody line");
        assert_eq!(with("Subject", &m), format!("Subject\n\n{m}"));
        let again = with(&said, &marker("[skip ci]", "fedcba987654"));
        assert_eq!(again.matches("[skip ci]").count(), 1);
        assert_eq!(carried(&again).as_deref(), Some("fedcba987654"));
    }

    #[test]
    fn words_of_the_author_are_never_taken_for_a_marker() {
        let own = "Fix\n\n[skip ci] because docs only\n\nfiles unchanged from abc, whose builds passed";
        assert_eq!(carried(own), None);
        assert_eq!(strip(own), own);
    }
}
