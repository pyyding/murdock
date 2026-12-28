use super::ProviderKind;
use crate::config::RepoRef;

pub fn parse_pr_url(text: &str) -> Option<(RepoRef, u64)> {
    let text = text.trim();
    if crate::link::is_link(text) {
        return None;
    }
    let rest = text.split_once("://").map(|(_, r)| r).unwrap_or(text);
    let (host, path) = rest.split_once('/')?;
    let host = host.rsplit('@').next().unwrap_or(host);
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    // A workspace or a repository may have such a name too, so it is the last one a number follows.
    let (marker, id) = segs.windows(2).enumerate().rev().find_map(|(i, s)| {
        let id =
            matches!(s[0], "pull-requests" | "pull" | "merge_requests").then(|| s[1].parse::<u64>().ok());
        Some((i, id??))
    })?;
    let mut owner_segs = &segs[..marker];
    if owner_segs.last() == Some(&"-") {
        owner_segs = &owner_segs[..owner_segs.len() - 1];
    }
    let (owner, repo) = owner_segs.split_last().map(|(r, o)| (o, *r))?;
    if owner.is_empty() {
        return None;
    }
    let provider = ProviderKind::from_host(host).or(match segs[marker] {
        "pull-requests" => Some(ProviderKind::Bitbucket),
        "pull" => Some(ProviderKind::GitHub),
        "merge_requests" => Some(ProviderKind::GitLab),
        _ => None,
    });
    Some((RepoRef { provider, workspace: owner.join("/"), repo: repo.to_string() }, id))
}

#[cfg(test)]
mod tests {
    use super::*;

    proptest::proptest! {
        #[test]
        fn a_link_names_its_pull_request_whatever_the_repository_is_called(
            host in proptest::sample::select(vec![
                ("bitbucket.org", "pull-requests", vec!["", "/diff", "/commits/7"]),
                ("github.com", "pull", vec!["", "/files", "/commits/7", "?a=1#pull/3"]),
                ("gitlab.com", "-/merge_requests", vec!["", "/diffs", "/pipelines"]),
            ]),
            names in proptest::collection::vec(
                proptest::sample::select(vec!["acme", "pull", "pull-requests", "merge_requests", "12"]), 2..5),
            id in 1u64..999,
            tail in 0usize..4,
        ) {
            let (host, marker, tails) = host;
            let names = if host == "gitlab.com" { &names[..] } else { &names[..2] };
            let full = names.join("/");
            let url = format!("https://{host}/{full}/{marker}/{id}{}", tails[tail % tails.len()]);
            let got = parse_pr_url(&url).map(|(r, id)| (r.full_name(), id));
            proptest::prop_assert_eq!(got, Some((full, id)), "{}", url);
        }
    }

    #[test]
    fn host_links_parse_and_other_text_does_not() {
        let (r, id) = parse_pr_url("https://bitbucket.org/acme/murdock/pull-requests/15/overview").unwrap();
        assert_eq!(
            (r.provider, r.full_name().as_str(), id),
            (Some(ProviderKind::Bitbucket), "acme/murdock", 15)
        );
        let (r, id) = parse_pr_url("https://github.com/zed-industries/zed/pull/12?diff=split#x").unwrap();
        assert_eq!(
            (r.provider, r.full_name().as_str(), id),
            (Some(ProviderKind::GitHub), "zed-industries/zed", 12)
        );
        let (r, id) = parse_pr_url("https://gitlab.com/grp/sub/proj/-/merge_requests/7").unwrap();
        assert_eq!((r.provider, r.full_name().as_str(), id), (Some(ProviderKind::GitLab), "grp/sub/proj", 7));
        let (r, _) = parse_pr_url("https://bb.example.com/ws/repo/pull-requests/1").unwrap();
        assert_eq!(r.provider, Some(ProviderKind::Bitbucket));
        for (url, repo, n) in [
            ("https://github.com/wei/pull/pull/12", "wei/pull", 12),
            ("https://github.com/pull/12/pull/5/files", "pull/12", 5),
            ("https://bitbucket.org/pull-requests/pull/pull-requests/3/diff", "pull-requests/pull", 3),
            ("https://gitlab.com/grp/sub/pull/7/-/merge_requests/3/diffs", "grp/sub/pull/7", 3),
        ] {
            let (r, id) = parse_pr_url(url).unwrap();
            assert_eq!((r.full_name().as_str(), id), (repo, n), "{url}");
        }
        assert!(parse_pr_url("https://github.com/pull/12").is_none(), "a repository, no pull request");
        assert!(parse_pr_url("hello world").is_none());
        assert!(parse_pr_url("https://bitbucket.org/ws/repo/branches").is_none());
        assert!(parse_pr_url("https://bitbucket.org/ws/repo/pull-requests/abc").is_none());
    }
}
