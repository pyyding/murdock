use crate::forge::{answers, expiry, github, gitlab};

fn host(cause: &(dyn std::error::Error + 'static)) -> Option<String> {
    use murdock_bitbucket as bitbucket;
    use murdock_jira as jira;
    if let Some(e) = cause.downcast_ref::<bitbucket::HttpError>() {
        return Some(refusal("Bitbucket", e.status, e.message()));
    }
    if let Some(e) = cause.downcast_ref::<github::HttpError>() {
        return Some(refusal("GitHub", e.status, Some(e.message.clone())));
    }
    if let Some(e) = cause.downcast_ref::<gitlab::HttpError>() {
        return Some(refusal("GitLab", e.status, Some(e.message.clone())));
    }
    if let Some(e) = cause.downcast_ref::<jira::HttpError>() {
        return Some(refusal("Jira", e.status, e.message()));
    }
    if let Some(e) = cause.downcast_ref::<expiry::Expired>() {
        let status = if e.why == expiry::Why::Lacks { 403 } else { 401 };
        return Some(refusal("The host", status, None));
    }
    if let Some(e) = cause.downcast_ref::<bitbucket::RateLimited>() {
        let wait = e.retry_after.map(|s| format!(" It asks to wait {} min", s.div_ceil(60).max(1)));
        return Some(format!("Bitbucket takes no more requests for now.{}", wait.unwrap_or_default()));
    }
    let (name, late) = if let Some(e) = cause.downcast_ref::<answers::Transport>() {
        (e.host, matches!(e.error, ureq::Error::Timeout(_)))
    } else {
        let e = cause.downcast_ref::<murdock_http::Transport>()?;
        (if e.host == "Jira" { "Jira" } else { "Bitbucket" }, e.timed_out)
    };
    Some(match late {
        true => format!("{name} did not answer in time"),
        false => format!("The computer cannot reach {name}"),
    })
}

fn refusal(name: &str, status: u16, why: Option<String>) -> String {
    let why = why
        .map(|w| w.split_whitespace().collect::<Vec<_>>().join(" "))
        .map(|w| w.trim_end_matches('.').to_string())
        .filter(|w| !w.is_empty() && !w.starts_with(['<', '{', '[']) && w.chars().count() <= 300);
    let because = why.map(|w| format!(": {w}")).unwrap_or_default();
    match status {
        401 => format!(
            "{name} no longer accepts this computer's token. Renew it in Settings on the computer{}",
            if because.is_empty() { String::new() } else { format!(". It said{because}") }
        ),
        403 => format!("{name} does not allow it{because}"),
        404 => {
            format!("{name} cannot find it{because}. It may be gone, or closed to this computer's account")
        }
        500.. => format!("{name} has trouble right now ({status}){because}"),
        _ => format!("{name} refused{because}"),
    }
}

pub(super) fn trouble(e: &anyhow::Error) -> String {
    let mut before = Vec::new();
    for cause in e.chain() {
        if let Some(words) = host(cause) {
            before.retain(|b: &String| !b.contains("://"));
            before.push(words);
            return before.join(": ");
        }
        before.push(cause.to_string());
    }
    format!("{e:#}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::{Context, anyhow};

    fn bitbucket(status: u16, body: &str) -> anyhow::Error {
        murdock_bitbucket::HttpError {
            status,
            url: "https://api.bitbucket.org/2.0/x".into(),
            body: body.into(),
        }
        .into()
    }

    #[test]
    fn a_refusal_says_what_happened_why_and_where_to_fix_it() {
        let because = r#"{"error":{"message":"At least 2 approvals are required."}}"#;
        assert_eq!(trouble(&bitbucket(400, because)), "Bitbucket refused: At least 2 approvals are required");
        assert_eq!(
            trouble(&bitbucket(401, "")),
            "Bitbucket no longer accepts this computer's token. Renew it in Settings on the computer"
        );
        let e = github::HttpError { status: 403, message: "Resource not accessible".into() };
        assert_eq!(trouble(&e.into()), "GitHub does not allow it: Resource not accessible");
        let late =
            murdock_http::Transport { host: "the host", timed_out: true, detail: "GET https://x".into() };
        assert_eq!(trouble(&late.into()), "Bitbucket did not answer in time");
    }

    #[test]
    fn what_was_being_done_is_kept() {
        let e = Err::<(), _>(bitbucket(500, "<html>")).context("#3 was pushed, not opened").unwrap_err();
        assert_eq!(trouble(&e), "#3 was pushed, not opened: Bitbucket has trouble right now (500)");
        assert_eq!(trouble(&anyhow!("inner").context("outer")), "outer: inner");
    }

    #[test]
    fn no_address_or_markup_reaches_a_person() {
        let bodies =
            ["", "<html><body>Bad gateway", r#"{"type":"error"}"#, r#"{"error":{"message":"{\"a\":1}"}}"#];
        for status in [400, 401, 403, 404, 409, 429, 500, 503] {
            for body in bodies {
                let wrapped = bitbucket(status, body).context("gitlab GET https://gitlab.com/api");
                for e in [bitbucket(status, body), wrapped] {
                    let s = trouble(&e);
                    assert!(!s.contains("://") && !s.contains(['<', '{']) && !s.ends_with('.'), "{s}");
                }
            }
        }
    }
}
