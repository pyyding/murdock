//! A press on this window's keyboard as the page's engine takes it: an X keysym, and the code of the
//! key on a US keyboard. The engine tells a held key from a new press by the code, so every key needs
//! one of its own; gpui says only what a key typed.

use gpui::{Keystroke, Modifiers};

/// The main rows of a US keyboard: the first key's code, and what each key types, plain and shifted.
const ROWS: [(u32, &str, &str); 6] = [
    (10, "1234567890-=", "!@#$%^&*()_+"),
    (24, "qwertyuiop[]", "QWERTYUIOP{}"),
    (38, "asdfghjkl;'", "ASDFGHJKL:\""),
    (49, "`", "~"),
    (51, "\\", "|"),
    (52, "zxcvbnm,./", "ZXCVBNM<>?"),
];

const NAMED: [(&str, u32, u32); 17] = [
    ("escape", 0xff1b, 9),
    ("backspace", 0xff08, 22),
    ("tab", 0xff09, 23),
    ("enter", 0xff0d, 36),
    ("space", 0x20, 65),
    ("home", 0xff50, 110),
    ("up", 0xff52, 111),
    ("pageup", 0xff55, 112),
    ("left", 0xff51, 113),
    ("right", 0xff53, 114),
    ("end", 0xff57, 115),
    ("down", 0xff54, 116),
    ("pagedown", 0xff56, 117),
    ("insert", 0xff63, 118),
    ("delete", 0xffff, 119),
    ("f11", 0xffc8, 95),
    ("f12", 0xffc9, 96),
];

/// The keysym and the code of `k`, if it is a key a page knows.
pub(super) fn key(k: &Keystroke) -> Option<(u32, u32)> {
    if let Some(&(_, sym, code)) = NAMED.iter().find(|(name, ..)| *name == k.key) {
        return Some((sym, code));
    }
    if let Some(n) = k.key.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=10).contains(&n).then(|| (0xffbd + n, 66 + n));
    }
    let typed = k.key_char.as_deref().and_then(only_char).filter(|c| !c.is_control());
    let plain = only_char(&k.key);
    let shifted = |c: char| if k.modifiers.shift { c.to_ascii_uppercase() } else { c };
    let c = typed.or(plain.map(shifted))?;
    // Latin-1 keysyms are the characters themselves; the rest are Unicode's, moved up.
    let sym = if (c as u32) < 0x100 { c as u32 } else { 0x0100_0000 | c as u32 };
    Some((sym, plain.and_then(code).or_else(|| code(c)).unwrap_or(0)))
}

fn only_char(text: &str) -> Option<char> {
    let mut chars = text.chars();
    chars.next().filter(|_| chars.next().is_none())
}

fn code(c: char) -> Option<u32> {
    ROWS.iter().find_map(|(first, plain, shifted)| {
        let at = plain.find(c).or_else(|| shifted.find(c))?;
        Some(first + at as u32)
    })
}

/// WPE's bits for what is held down.
pub(super) fn held(m: &Modifiers) -> u32 {
    (m.control as u32) | (m.shift as u32) << 1 | (m.alt as u32) << 2 | (m.platform as u32) << 3
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(key: &str, typed: Option<&str>, modifiers: Modifiers) -> Keystroke {
        Keystroke { modifiers, key: key.into(), key_char: typed.map(Into::into) }
    }

    #[test]
    fn a_key_is_the_character_it_types_and_keeps_its_place() {
        let none = Modifiers::none();
        assert_eq!(key(&stroke("a", Some("a"), none)), Some((0x61, 38)));
        assert_eq!(key(&stroke("a", Some("A"), Modifiers::shift())), Some((0x41, 38)));
        // Shift let go first: the same key comes up.
        assert_eq!(
            key(&stroke("!", Some("!"), none)).unwrap().1,
            key(&stroke("1", Some("1"), none)).unwrap().1
        );
        assert_eq!(key(&stroke("c", None, Modifiers::control())), Some((0x63, 54)));
        assert_eq!(key(&stroke("c", Some("\u{3}"), Modifiers::control())), Some((0x63, 54)));
        assert_eq!(key(&stroke("space", Some(" "), none)), Some((0x20, 65)));
        assert_eq!(key(&stroke("f5", None, none)), Some((0xffc2, 71)));
        assert_eq!(key(&stroke("q", Some("ๆ"), none)), Some((0x0100_0e46, 24)));
        assert_eq!(key(&stroke("ä", Some("ä"), none)), Some((0xe4, 0)));
        assert_eq!(key(&stroke("audiomute", None, none)), None);
    }

    #[test]
    fn no_two_keys_share_a_code() {
        let mut codes: Vec<u32> = NAMED.iter().map(|n| n.2).chain((1..=10).map(|n| 66 + n)).collect();
        for (first, plain, shifted) in ROWS {
            assert_eq!(plain.len(), shifted.len());
            codes.extend(first..first + plain.len() as u32);
        }
        let n = codes.len();
        codes.sort();
        codes.dedup();
        assert_eq!(codes.len(), n);
    }
}
