use super::{Capabilities, Forge, ProviderKind, PullRequest};
use anyhow::{Result, bail};

/// A repository read from git alone.
#[derive(Default)]
pub struct LocalForge {
    /// Origin is on a host, and no connection is there to ask it by: what is there is not known.
    pub unasked: bool,
}

fn no_host<T>() -> Result<T> {
    bail!(
        "no code host is connected for this repository, and this needs one: connect its host in Settings › Repositories"
    )
}

/// Every call of `Forge` that needs a host, each refused by `$refusal`. They have no body in the trait, so that the
/// compiler names one a host lacks.
macro_rules! refuse_all {
    ($refusal:ident) => {
        fn get_pr(&self, _: u64) -> Result<$crate::forge::PullRequest> {
            $refusal()
        }
        fn comments(&self, _: u64) -> Result<Vec<$crate::forge::Comment>> {
            $refusal()
        }
        fn commit_builds(&self, _: u64, _: &str) -> Result<Vec<$crate::forge::Build>> {
            $refusal()
        }
        fn built_before(&self, _: u64, _: &str) -> Result<bool> {
            $refusal()
        }
        fn commits_of(&self, _: u64) -> Result<Vec<String>> {
            $refusal()
        }
        fn comment(
            &self,
            _: $crate::forge::Posting,
            _: u64,
            _: &str,
            _: &$crate::forge::CommentOn,
        ) -> Result<$crate::forge::Comment> {
            $refusal()
        }
        fn create_pr(&self, _: &$crate::forge::CreatePr) -> Result<$crate::forge::PullRequest> {
            $refusal()
        }
        fn approve(&self, _: u64, _: &str) -> Result<()> {
            $refusal()
        }
        fn unapprove(&self, _: u64) -> Result<()> {
            $refusal()
        }
        fn request_changes(&self, _: u64, _: &str) -> Result<()> {
            $refusal()
        }
        fn merge(&self, _: u64, _: &$crate::forge::MergeRequest) -> Result<$crate::forge::MergeAnswer> {
            $refusal()
        }
        fn decline(&self, _: u64, _: Option<&str>) -> Result<$crate::forge::PullRequest> {
            $refusal()
        }
        fn update_pr_destination(&self, _: u64, _: &str) -> Result<$crate::forge::PullRequest> {
            $refusal()
        }
        fn update_pr_text(
            &self,
            _: u64,
            _: Option<&str>,
            _: Option<&str>,
        ) -> Result<$crate::forge::PullRequest> {
            $refusal()
        }
    };
}
pub(super) use refuse_all;

/// What is offered where no host answers.
pub(super) fn no_host_does() -> Capabilities {
    Capabilities {
        decline_takes_why: false,
        merge_strategies: Vec::new(),
        request_changes: false,
        deletes_source_on_merge: false,
        merges_stacks: false,
        merge_after_squash: false,
        strategies_read: true,
        authors_approve: true,
        rerequests: false,
        skip_ci: None,
    }
}

impl Forge for LocalForge {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Local
    }
    fn is_away(&self) -> bool {
        self.unasked
    }
    fn owner(&self) -> crate::review::private::Owner {
        crate::review::private::Owner::local()
    }
    fn capabilities(&self) -> Capabilities {
        no_host_does()
    }
    fn list_open_prs(&self) -> Result<Vec<PullRequest>> {
        Ok(Vec::new())
    }
    fn list_prs(&self, _: &super::filter::Filter, _: usize) -> Result<Vec<PullRequest>> {
        Ok(Vec::new())
    }
    fn pr_for_branch(&self, _: &str) -> Result<Option<PullRequest>> {
        Ok(None)
    }
    refuse_all!(no_host);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A local forge stands for origin in a folder as much as for no origin: what it refuses
    /// asks for a host, not for an origin the repository may already have.
    #[test]
    fn a_write_asks_for_a_host_not_an_origin() {
        let says = format!("{:#}", LocalForge::default().approve(1, "abc").unwrap_err());
        assert!(says.contains("no code host is connected"), "{says}");
        assert!(!says.contains("add origin"), "{says}");
    }
}
