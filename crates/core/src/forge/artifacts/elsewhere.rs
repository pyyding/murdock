//! What a page names of other sites, as far as `page::policy` lets it in once it is allowed: https alone. Somebody
//! else wrote the page, so it is gone through once, whatever is left open in it.

use std::sync::LazyLock;

use regex::Regex;

static STYLE: LazyLock<Regex> = LazyLock::new(|| {
    let quote = r#"(?:["']|&quot;|&#39;|&#x27;)"#;
    // Of a set any one may be it, after others in quotes or in brackets.
    let set = r#"\bimage-set\((?:[^()"']|"[^"]*"|'[^']*'|\([^)]*\))*"#;
    Regex::new(&format!(r"(?i)(?:\burl\(|@import)\s*{quote}?\s*https:|{set}{quote}\s*https:")).unwrap()
});
static STYLE_NOTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)/\*.*?(?:\*/|\z)").unwrap());
static IMPORT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?:\bimport\s*\(?|\bfrom)\s*["'`]https:"#).unwrap());

/// Between these a browser reads words and no tags.
const WORDS: [&str; 7] = ["script", "style", "title", "textarea", "iframe", "xmp", "noframes"];

/// Whether `html` names a script, a style, a font or a picture that loads once other sites are let in. Scripts count
/// where `scripts` run. Read from its text alone: what a script puts together as it runs is missed.
pub fn from_other_sites(html: &str, scripts: bool) -> bool {
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        if rest.starts_with("!--") {
            // From its own dashes on, as `<!-->` is a whole one.
            let Some(end) = rest[1..].find("-->") else { return false };
            rest = &rest[end + 4..];
            continue;
        }
        if !rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        let Some((tag, after)) = Tag::read(rest) else { return false };
        rest = after;
        if tag.loads(scripts) {
            return true;
        }
        if WORDS.contains(&&*tag.name) || scripts && tag.name == "noscript" {
            let end = closes(rest, &tag.name);
            let words = &rest[..end];
            if match &*tag.name {
                "style" => styled(words),
                "script" => scripts && tag.imports(words),
                _ => false,
            } {
                return true;
            }
            rest = &rest[end..];
        }
    }
    false
}

/// Where `</name` is in `html`, or its end.
fn closes(html: &str, name: &str) -> usize {
    let is = |at: &usize| {
        html.as_bytes()[at + 2..].get(..name.len()).is_some_and(|n| n.eq_ignore_ascii_case(name.as_bytes()))
    };
    html.match_indices("</").map(|(at, _)| at).find(is).unwrap_or(html.len())
}

struct Tag<'a> {
    name: String,
    has: Vec<(String, &'a str)>,
}

impl<'a> Tag<'a> {
    /// The tag `html` goes on with after its `<`, and what comes after it. `None` where it never ends.
    fn read(html: &'a str) -> Option<(Self, &'a str)> {
        let space = |c: char| c.is_ascii_whitespace() || c == '/';
        let end = html.find(|c| space(c) || c == '>')?;
        let mut tag = Tag { name: html[..end].to_ascii_lowercase(), has: Vec::new() };
        let mut rest = &html[end..];
        loop {
            rest = rest.trim_start_matches(space);
            if let Some(after) = rest.strip_prefix('>') {
                return Some((tag, after));
            }
            // A `=` in front is a letter of the name.
            let first = rest.chars().next()?.len_utf8();
            let end = first + rest[first..].find(|c| space(c) || matches!(c, '=' | '>'))?;
            let name = rest[..end].to_ascii_lowercase();
            rest = &rest[end..];
            let Some(given) = rest.trim_start().strip_prefix('=') else {
                tag.has.push((name, ""));
                continue;
            };
            let given = given.trim_start();
            let (value, after) = match given.chars().next()? {
                quote @ ('"' | '\'') => given[1..].split_once(quote)?,
                _ => given.split_at(given.find(|c: char| c.is_ascii_whitespace() || c == '>')?),
            };
            tag.has.push((name, value));
            rest = after;
        }
    }

    fn get(&self, name: &str) -> &'a str {
        // The first of two counts.
        self.has.iter().find(|(n, _)| n == name).map_or("", |(_, value)| value)
    }

    fn loads(&self, scripts: bool) -> bool {
        let names = |of: &[&str]| of.iter().any(|name| https(self.get(name)));
        let set = |name| self.get(name).split([',', ' ', '\t', '\n', '\r']).any(https);
        let itself = match &*self.name {
            "script" => scripts && names(&["src", "href", "xlink:href"]),
            "img" => names(&["src"]) || set("srcset"),
            // Of a film or a sound it has a `src`, which stays shut.
            "source" => set("srcset"),
            "input" => self.get("type").eq_ignore_ascii_case("image") && names(&["src"]),
            "video" => names(&["poster"]),
            "image" | "feimage" => names(&["href", "xlink:href"]),
            "link" => self.links(scripts) && (names(&["href"]) || set("imagesrcset")),
            _ => false,
        };
        itself || names(&["background"]) || styled(self.get("style"))
    }

    fn links(&self, scripts: bool) -> bool {
        let is =
            |what: &str| self.get("rel").split_ascii_whitespace().any(|rel| rel.eq_ignore_ascii_case(what));
        let early = match self.get("as").to_ascii_lowercase().as_str() {
            "script" => scripts,
            kind => matches!(kind, "style" | "font" | "image"),
        };
        is("stylesheet") || is("modulepreload") && scripts || is("preload") && early
    }

    fn imports(&self, words: &str) -> bool {
        let kind = self.get("type").to_ascii_lowercase();
        match kind.as_str() {
            "importmap" => words.contains("\"https:"),
            data if data.contains("json") => false,
            _ => IMPORT.is_match(words),
        }
    }
}

fn https(address: &str) -> bool {
    address.trim_start().get(..6).is_some_and(|scheme| scheme.eq_ignore_ascii_case("https:"))
}

fn styled(css: &str) -> bool {
    !css.is_empty() && STYLE.is_match(&STYLE_NOTE.replace_all(css, " "))
}

#[cfg(test)]
mod tests {
    use super::from_other_sites as named_in;

    #[test]
    fn a_page_names_what_it_would_load_from_another_site() {
        for (page, scripts) in [
            ("<p><IMG alt='a > b' SRC=' https://a.test/x.png'>", false),
            ("<img srcset='x.png 1x,https://a.test/y.png 2x'>", false),
            ("<picture><source srcset=https://a.test/x.webp></picture>", false),
            ("<video poster='https://a.test/x.png'></video>", false),
            ("<svg><image xlink:href='https://a.test/x.png'/></svg>", false),
            ("<link rel='preload Stylesheet' href=https://a.test/x.css>", false),
            ("<style>/* a */ @import 'https://a.test/x.css';</style>", false),
            ("<style>@font-face { src: local(x), url( \"https://a.test/x.woff2\") }</style>", false),
            (
                "<style>p { background: image-set('data:a/b;c,(' 1x, 'https://a.test/x.png' 2x) }</style>",
                false,
            ),
            ("<link rel=preload as=font href=https://a.test/x.woff2>", false),
            ("<div style='background: url(&quot;https://a.test/x.png&quot;)'>", false),
            ("<noscript><img src=https://a.test/x.png></noscript>", false),
            ("<!--> <img src=https://a.test/x.png>", false),
            ("<a title=it's></a><img src=https://a.test/x.png>", false),
            ("<script src='https://a.test/x.js'></script>", true),
            ("<script type=module>import{a}from\"https://a.test/x.js\"</script>", true),
            ("<script>const a = await import('https://a.test/x.js')</script>", true),
            ("<script type=importmap>{\"imports\": {\"a\": \"https://a.test/x.js\"}}</script>", true),
        ] {
            assert_eq!(named_in(page, true), !page.contains("noscript"), "{page}");
            assert_eq!(named_in(page, false), !scripts, "no script runs: {page}");
        }
    }

    #[test]
    fn a_page_that_loads_nothing_of_another_site_names_none() {
        for page in [
            "",
            "<",
            "<img src=data:image/png;base64,AA== alt=https://a.test>",
            "<a href='https://a.test' title='<img src=https://a.test/x.png>'>https://a.test</a>",
            "<img src=http://a.test/x.png><img src=//a.test/x.png>",
            "<link rel=preconnect href=https://a.test><link rel=canonical href=https://a.test>",
            "<link rel=preload as=fetch href=https://a.test/x.json>",
            "<style>p { background: image-set('x.png' 1x) } /* */ a::after { content: 'https:' }</style>",
            "<iframe src=https://a.test></iframe><video src=https://a.test/x.mp4></video>",
            "<video><source src=https://a.test/x.mp4></video><form action=https://a.test></form>",
            "<!-- <img src=https://a.test/x.png> --><p>",
            "<style>/* url(https://a.test/x.png) */ p { color: red }</style>",
            "<textarea><img src=https://a.test/x.png></textarea>",
            "<script>fetch('https://a.test'); const a = '<img src=https://a.test/x.png>'</script>",
            "<script type='application/ld+json'>{\"@context\": \"https://schema.org\"}</script>",
            "&lt;img src=https://a.test/x.png>",
            "<!-- <img src=https://a.test/x.png>",
            "<img src='https://a.test/x.png",
        ] {
            assert!(!named_in(page, true) && !named_in(page, false), "{page}");
        }
    }
}
