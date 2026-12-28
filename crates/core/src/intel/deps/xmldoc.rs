//! A library that ships no source but its compiler's doc file: NuGet's `lib/<tfm>/<Name>.xml`
//! beside every assembly. That file is the `///` comments of the source, one `<member>` per
//! declaration, named by its full id (`T:Newtonsoft.Json.JsonConvert`,
//! `M:Newtonsoft.Json.JsonConvert.SerializeObject(System.Object)`). The member is cut out of
//! the file as it stands, so the card is a window onto a real file like any other.

use super::super::symbols::{Kind, Symbol};

/// One `<member>` whose name is the one wanted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// `Newtonsoft.Json.JsonConvert.SerializeObject`, the kind letter and parameters dropped.
    pub qualified: String,
    pub symbol: Symbol,
}

/// What an id's letter says it is.
fn kind(letter: char) -> Option<Kind> {
    Some(match letter {
        'T' => Kind::Type,
        'M' => Kind::Method,
        'P' | 'F' | 'E' => Kind::Field,
        _ => return None,
    })
}

/// `Newtonsoft.Json.JsonConvert.SerializeObject` out of
/// `M:Newtonsoft.Json.JsonConvert.SerializeObject(System.Object)`; generic arity (`` `1 ``)
/// dropped.
fn full(id: &str) -> Option<(char, String)> {
    let (letter, rest) = id.split_once(':')?;
    let letter = letter.chars().next()?;
    let rest = rest.split('(').next()?;
    let mut out = String::with_capacity(rest.len());
    let mut skip = false;
    for c in rest.chars() {
        match c {
            '`' => skip = true,
            '.' => {
                skip = false;
                out.push(c);
            }
            _ if skip => {}
            _ => out.push(c),
        }
    }
    Some((letter, out))
}

/// The members named `want` in one doc file, reached through one of `namespaces` (the file's
/// `using` lines) and, when the click came through a type (`JsonConvert.SerializeObject`),
/// inside that type. No namespaces means any.
pub fn find(
    text: &str,
    namespaces: &[String],
    want: &str,
    container: Option<&str>,
    on_value: bool,
) -> Vec<Member> {
    let parents: Vec<String> = match container {
        Some(c) => namespaces.iter().map(|n| format!("{n}.{c}")).collect(),
        None => namespaces.to_vec(),
    };
    let mut out: Vec<Member> = Vec::new();
    let mut open: Option<usize> = None;
    let needle = format!(".{want}");
    for (ix, line) in text.split('\n').enumerate() {
        let no = ix as u32 + 1;
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("<member name=\"") {
            open = None;
            let Some(id) = rest.split('"').next() else { continue };
            if !id.contains(&needle) {
                continue;
            }
            let Some((letter, qualified)) = full(id) else { continue };
            let Some(kind) = kind(letter) else { continue };
            let Some((parent, name)) = qualified.rsplit_once('.') else { continue };
            if name != want {
                continue;
            }
            // With no type to go through, a method of any type in the namespace: an extension
            // method (`ProcessingExtensions.Mutate`) is how C# gives a type a member.
            // Only for a click through a value: a bare `Console` is a type, not Serilog's
            // `WriteTo.Console()`.
            let in_type = |ns: &String| {
                on_value && kind == Kind::Method && parent.rsplit_once('.').is_some_and(|(n, _)| n == ns)
            };
            let fits = match (parents.is_empty(), container) {
                (false, Some(_)) => parents.iter().any(|p| p == parent),
                (false, None) => parents.iter().any(|p| p == parent || in_type(p)),
                (true, Some(c)) => parent.rsplit('.').next() == Some(c),
                (true, None) => true,
            };
            if !fits {
                continue;
            }
            // Overloads are one name: the first is the card, the rest the reader scrolls to.
            if out.iter().any(|m| m.qualified == qualified) {
                continue;
            }
            let ends_here = t.ends_with("/>");
            out.push(Member {
                qualified,
                symbol: Symbol {
                    name: want.to_string(),
                    kind,
                    start: no,
                    end: no,
                    line: no,
                    parent: None,
                    bases: None,
                    body: None,
                },
            });
            if !ends_here {
                open = Some(out.len() - 1);
            }
        } else if t.starts_with("</member>")
            && let Some(at) = open.take()
        {
            out[at].symbol.end = no;
        }
    }
    // A type before its members of the same name, a nearer namespace (the first `using`) first.
    out.sort_by_key(|m| {
        (m.symbol.kind != Kind::Type, parents.iter().position(|p| m.qualified.starts_with(p)))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = r#"<?xml version="1.0"?>
<doc>
    <members>
        <member name="T:Newtonsoft.Json.JsonConvert">
            <summary>
            Provides methods for converting between .NET types and JSON types.
            </summary>
        </member>
        <member name="M:Newtonsoft.Json.JsonConvert.SerializeObject(System.Object)">
            <summary>Serializes the specified object to a JSON string.</summary>
        </member>
        <member name="M:Newtonsoft.Json.JsonConvert.SerializeObject(System.Object,Newtonsoft.Json.Formatting)">
            <summary>Serializes, formatted.</summary>
        </member>
        <member name="T:Newtonsoft.Json.Linq.JToken`1">
            <summary>A token.</summary>
        </member>
        <member name="F:Other.JsonConvert.True" />
    </members>
</doc>
"#;

    #[test]
    fn a_type_is_its_member_element_reached_through_the_using() {
        let ns = vec!["Newtonsoft.Json".to_string()];
        let found = find(DOC, &ns, "JsonConvert", None, false);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].qualified, "Newtonsoft.Json.JsonConvert");
        assert_eq!((found[0].symbol.start, found[0].symbol.end, found[0].symbol.kind), (4, 8, Kind::Type));
        // A namespace the file does not use does not reach it.
        assert!(find(DOC, &["System".to_string()], "JsonConvert", None, false).is_empty());
    }

    #[test]
    fn a_member_through_its_type_is_one_card_for_its_overloads() {
        let ns = vec!["Newtonsoft.Json".to_string()];
        let found = find(DOC, &ns, "SerializeObject", Some("JsonConvert"), false);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].qualified, "Newtonsoft.Json.JsonConvert.SerializeObject");
        assert_eq!(found[0].symbol.kind, Kind::Method);
        // Generic arity is not part of the name.
        let generic = find(DOC, &["Newtonsoft.Json.Linq".to_string()], "JToken", None, false);
        assert_eq!(generic[0].qualified, "Newtonsoft.Json.Linq.JToken");
        // A self-closing member is one line.
        let field = find(DOC, &[], "True", Some("JsonConvert"), false);
        assert_eq!((field[0].symbol.start, field[0].symbol.end), (18, 18));
        // A method called on a value is any of the namespace's (an extension method), but a
        // bare name is not.
        let ns = vec!["Newtonsoft.Json".to_string()];
        assert_eq!(find(DOC, &ns, "SerializeObject", None, true).len(), 1);
        assert!(find(DOC, &ns, "SerializeObject", None, false).is_empty());
    }
}
