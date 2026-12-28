use murdock_core::forge::access::{self, Action};

use super::Main;

impl crate::app::Repos {
    pub(super) fn denied(&self, repo: usize, action: Action) -> Option<String> {
        let r = self.get(repo)?;
        let id = self.connection_id(repo)?;
        let s = &r.session;
        let slug = (!s.repo.is_local()).then(|| format!("{}/{}", s.repo.workspace, s.repo.repo));
        access::blocked(s.forge.kind(), &id, slug.as_deref(), action)
    }
}

impl Main {
    pub(super) fn denied_here(&self, action: Action) -> Option<String> {
        self.repos.denied(self.reading.detail_repo()?, action)
    }
}
