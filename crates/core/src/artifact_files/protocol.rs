use anyhow::Result;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const VERSION: u64 = 1;
/// Said for a refusal that gave no `error`.
pub const NO_WORDS: &str = "the adapter refused";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
}

impl Identity {
    pub fn label(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub ops: Vec<String>,
    #[serde(default)]
    pub serves: Vec<String>,
    #[serde(default)]
    pub max_bytes: Option<u64>,
    #[serde(default)]
    pub forges: Vec<String>,
}

impl Hello {
    pub fn can(&self, op: &str) -> bool {
        self.ops.iter().any(|o| o == op)
    }

    pub fn serves(&self, url: &str) -> bool {
        let lower = url.to_ascii_lowercase();
        if ["..", "?", "#", "%2e", "%2f", "\\"].iter().any(|bad| lower.contains(bad)) {
            return false;
        }
        self.serves.iter().any(|p| matches(p, url))
    }
}

fn matches(pattern: &str, url: &str) -> bool {
    let (p, u): (Vec<&str>, Vec<&str>) = (pattern.split('/').collect(), url.split('/').collect());
    p.len() == u.len() && p.iter().zip(&u).all(|(p, u)| if *p == "*" { !u.is_empty() } else { p == u })
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scope {
    pub forge: String,
    pub workspace: String,
    pub repo: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<u64>,
    #[serde(skip)]
    pub identity: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Unreachable,
    SignedOut,
    WrongIdentity,
    /// The person has not let the adapter reach what it needs: where they tried, they are asked (`allow`).
    NotAllowed,
    Unsupported,
    TooBig,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub kind: Kind,
    pub message: String,
    /// What the host said, where it refuses the account or the token and not this file.
    pub access: Option<String>,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Refused {}

impl Refused {
    pub fn new(kind: Kind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into(), access: None }
    }

    pub fn kind_of(e: &anyhow::Error) -> Kind {
        e.chain().find_map(|c| c.downcast_ref::<Refused>()).map_or(Kind::Other, |r| r.kind)
    }

    /// Whether `e` refuses the file itself (its type, its size), so another way may take it.
    /// Any other failure (signed out, unreachable, the wrong account) is the same for every file.
    pub fn about_the_file(e: &anyhow::Error) -> bool {
        matches!(Self::kind_of(e), Kind::Unsupported | Kind::TooBig)
    }
}

pub fn request(op: &str, mut fields: Value) -> Value {
    fields["v"] = json!(VERSION);
    fields["op"] = json!(op);
    fields
}

/// A `put` or an `attach` of one file.
pub fn put(op: &str, scope: &Scope, name: &str, mime: &str, bytes: &[u8]) -> Value {
    request(
        op,
        json!({
            "scope": scope,
            "name": name,
            "type": mime,
            "data": base64::engine::general_purpose::STANDARD.encode(bytes),
        }),
    )
}

pub fn answer(v: Value) -> Result<Value> {
    if v.get("ok").and_then(Value::as_bool) == Some(true) {
        return Ok(v);
    }
    let message = v.get("error").and_then(Value::as_str).unwrap_or(NO_WORDS).to_string();
    let kind = v.get("kind").and_then(|k| serde_json::from_value(k.clone()).ok()).unwrap_or(Kind::Other);
    Err(Refused::new(kind, message).into())
}

pub fn identity_of(v: &Value) -> Option<Identity> {
    serde_json::from_value(v.get("identity")?.clone()).ok()
}

/// What the person has to allow before the adapter can do all it does (`whoami`'s `blocked`).
pub fn blocked_of(v: &Value) -> Vec<String> {
    v.get("blocked").and_then(|b| serde_json::from_value(b.clone()).ok()).unwrap_or_default()
}

pub fn data_of(v: &Value) -> Result<Vec<u8>> {
    let data =
        v.get("data").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("no file in the answer"))?;
    Ok(base64::engine::general_purpose::STANDARD.decode(data)?)
}

pub fn mime(name: &str) -> &'static str {
    match name.rsplit('.').next().map(str::to_ascii_lowercase).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("mp4" | "m4v") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mov") => "video/quicktime",
        Some("pdf") => "application/pdf",
        Some("csv") => "text/csv",
        Some("json") => "application/json",
        Some("html" | "htm") => "text/html",
        Some("md") => "text/markdown",
        Some("txt") => "text/plain",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_adapter_serves_only_the_addresses_it_claims() {
        let h = Hello { serves: vec!["https://bitbucket.org/*/*/images/*".into()], ..Default::default() };
        assert!(h.serves("https://bitbucket.org/%7B%7D/x/images/1.png"));
        assert!(!h.serves("https://bitbucket.org/account/admin"));
        assert!(!h.serves("https://bitbucket.org/a/b/images/../x"));
        assert!(!h.serves("https://bitbucket.org/a/b/images/%2e%2e"));
        assert!(!h.serves("https://bitbucket.org/a/b/images/x#y"));
        assert!(!h.serves("https://bitbucket.org/a/b/images/"));
        assert!(!h.serves("https://example.com/c.png"));
    }

    #[test]
    fn a_refusal_carries_its_kind_and_one_without_is_other() {
        let e = answer(json!({"ok": false, "kind": "wrong_identity", "error": "x"})).unwrap_err();
        assert_eq!(Refused::kind_of(&e), Kind::WrongIdentity);
        let e = answer(json!({"ok": false, "kind": "something_new", "error": "x"})).unwrap_err();
        assert_eq!(Refused::kind_of(&e), Kind::Other);
        let e = answer(json!({"ok": false, "error": "unknown request hello"})).unwrap_err();
        assert_eq!(Refused::kind_of(&e), Kind::Other);
        assert!(answer(json!({"ok": true})).is_ok());
        assert!(Refused::about_the_file(&Refused::new(Kind::TooBig, "big").into()));
        assert!(Refused::about_the_file(&Refused::new(Kind::Unsupported, "no").into()));
        assert!(!Refused::about_the_file(&Refused::new(Kind::SignedOut, "out").into()));
        assert!(!Refused::about_the_file(&anyhow::anyhow!("a network error")));
    }

    /// The browser adapter's `put` takes `image/*` and `video/*` alone, so every file a
    /// description shows must go up as one of those.
    #[test]
    fn every_picture_and_recording_goes_up_as_a_picture_or_video_type() {
        use crate::review::attachments::{FileKind, PICTURES, RECORDINGS};
        for ext in PICTURES.iter().chain(RECORDINGS) {
            let name = format!("a.{ext}");
            assert!(matches!(FileKind::of(&name), Some(FileKind::Image | FileKind::Video)), "{name}");
            let t = mime(&name);
            assert!(t.starts_with("image/") || t.starts_with("video/"), "{name} goes up as {t}");
        }
    }

    #[test]
    fn a_request_names_its_version_and_scope() {
        let s = Scope {
            forge: "bitbucket".into(),
            workspace: "w".into(),
            repo: "r".into(),
            pr: None,
            identity: Some("me".into()),
        };
        let v = put("put", &s, "a.png", "image/png", b"hi");
        assert_eq!(v["v"], 1);
        assert_eq!(v["op"], "put");
        assert_eq!(v["scope"], json!({"forge": "bitbucket", "workspace": "w", "repo": "r"}));
        assert_eq!(v["data"], "aGk=");
        assert_eq!(identity_of(&json!({"identity": {"id": "u"}})).unwrap().id, "u");
    }
}
