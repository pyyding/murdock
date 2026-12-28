//! `/repositories/{workspace}/{repo_slug}/pipelines`, as the host documents it: starting a
//! pipeline, reading it and its steps, and a step's log.

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::json;

use crate::{Client, urlencode};

#[derive(Debug, Clone, Deserialize)]
pub struct Pipeline {
    pub uuid: String,
    pub build_number: Option<u64>,
    pub state: PipelineState,
    pub target: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PipelineState {
    /// `PENDING`, `IN_PROGRESS`, `COMPLETED`, …
    pub name: String,
    pub result: Option<Named>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Named {
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Step {
    pub uuid: String,
    pub name: Option<String>,
    pub state: PipelineState,
    pub duration_in_seconds: Option<u64>,
    pub started_on: Option<String>,
}

/// One case of a step's test report (`test_reports/test_cases`).
#[derive(Debug, Clone, Deserialize)]
pub struct TestCase {
    pub uuid: String,
    pub name: Option<String>,
    pub fully_qualified_name: Option<String>,
    /// `PASSED`, `FAILED`, `ERROR`, `SKIPPED`.
    pub status: Option<String>,
}

/// Why a test case failed (`test_case_reasons`).
#[derive(Debug, Clone, Deserialize)]
pub struct TestCaseReason {
    pub message: Option<String>,
    pub stack_trace: Option<String>,
}

pub struct Pipelines<'a> {
    client: &'a Client,
    base: String,
}

impl<'a> Pipelines<'a> {
    pub(crate) fn new(client: &'a Client, workspace: &str, slug: &str) -> Self {
        Pipelines {
            client,
            base: format!("/repositories/{}/{}/pipelines", urlencode(workspace), urlencode(slug)),
        }
    }

    /// `POST /pipelines/`: run `branch`'s pipeline — its custom pipeline `custom` where one is
    /// named, else the one its push would run — with `variables`.
    pub fn start(
        &self,
        branch: &str,
        custom: Option<&str>,
        variables: &[(String, String)],
    ) -> Result<Pipeline> {
        let mut target = json!({"type": "pipeline_ref_target", "ref_type": "branch", "ref_name": branch});
        if let Some(name) = custom {
            target["selector"] = json!({"type": "custom", "pattern": name});
        }
        let vars: Vec<_> = variables.iter().map(|(k, v)| json!({"key": k, "value": v})).collect();
        self.client.post(&format!("{}/", self.base), &json!({"target": target, "variables": vars}))
    }

    /// `GET /pipelines/{uuid}`.
    pub fn get(&self, uuid: &str) -> Result<Pipeline> {
        self.client.get(&format!("{}/{}", self.base, urlencode(uuid)))
    }

    /// Pipeline `id` by its uuid, or by its build number when that is what a link named.
    pub fn resolve(&self, id: &str) -> Result<Pipeline> {
        self.get(id).or_else(|e| self.by_number(id).ok_or(e))
    }

    /// Run pipeline `id` (its uuid or build number) again: a new pipeline with the same
    /// target — the branch or commit and the custom pipeline it ran. Bitbucket's own Rerun
    /// does the same; variables it was given are not carried over.
    pub fn rerun(&self, id: &str) -> Result<Pipeline> {
        let old = self.resolve(id)?;
        let target = old.target.context("the pipeline has no target to run again")?;
        self.client.post(&format!("{}/", self.base), &json!({"target": rerun_target(&target)}))
    }

    /// The pipeline with build number `n` among the most recent ones, for a host that takes
    /// only a uuid in the path: a status links its run by number.
    fn by_number(&self, n: &str) -> Option<Pipeline> {
        let n: u64 = n.parse().ok()?;
        let url = self.client.url(&format!("{}/?sort=-created_on&pagelen=100", self.base));
        let recent: Vec<Pipeline> = self.client.paged(&url, 3).ok()?;
        recent.into_iter().find(|p| p.build_number == Some(n))
    }

    /// `GET /pipelines/{uuid}/steps/`.
    pub fn steps(&self, uuid: &str) -> Result<Vec<Step>> {
        self.client
            .paged(&self.client.url(&format!("{}/{}/steps/?pagelen=100", self.base, urlencode(uuid))), 5)
    }

    /// `GET /pipelines/{uuid}/steps/{step}/log`: the step's output as text.
    pub fn log(&self, uuid: &str, step: &str) -> Result<String> {
        self.client.get_text(&format!("{}/{}/steps/{}/log", self.base, urlencode(uuid), urlencode(step)))
    }

    /// `GET /pipelines/{uuid}/steps/{step}/test_reports/test_cases`: every case the step's
    /// test report holds.
    pub fn test_cases(&self, uuid: &str, step: &str) -> Result<Vec<TestCase>> {
        self.client.paged(
            &self.client.url(&format!(
                "{}/{}/steps/{}/test_reports/test_cases?pagelen=100",
                self.base,
                urlencode(uuid),
                urlencode(step)
            )),
            10,
        )
    }

    /// `GET /pipelines/{uuid}/steps/{step}/test_reports/test_cases/{case}/test_case_reasons`.
    pub fn test_case_reasons(&self, uuid: &str, step: &str, case: &str) -> Result<TestCaseReason> {
        self.client.get(&format!(
            "{}/{}/steps/{}/test_reports/test_cases/{}/test_case_reasons",
            self.base,
            urlencode(uuid),
            urlencode(step),
            urlencode(case)
        ))
    }
}

/// What of a read pipeline's target a new one is started with: the kind, the ref, the
/// selector and the commit by its hash, without the links the host adds when it answers.
fn rerun_target(t: &serde_json::Value) -> serde_json::Value {
    let mut out = serde_json::Map::new();
    for k in ["type", "ref_type", "ref_name", "selector", "source", "destination", "pullrequest"] {
        if let Some(v) = t.get(k) {
            out.insert(k.into(), v.clone());
        }
    }
    if let Some(hash) = t.pointer("/commit/hash") {
        out.insert("commit".into(), json!({"type": "commit", "hash": hash}));
    }
    serde_json::Value::Object(out)
}

impl Client {
    pub fn pipelines(&self, workspace: &str, slug: &str) -> Pipelines<'_> {
        Pipelines::new(self, workspace, slug)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rerun_keeps_the_ref_selector_and_commit_and_drops_the_links() {
        let read = json!({
            "type": "pipeline_ref_target", "ref_type": "branch", "ref_name": "main",
            "selector": {"type": "custom", "pattern": "deploy"},
            "commit": {"type": "commit", "hash": "abc", "links": {"self": {"href": "x"}}},
        });
        assert_eq!(
            rerun_target(&read),
            json!({
                "type": "pipeline_ref_target", "ref_type": "branch", "ref_name": "main",
                "selector": {"type": "custom", "pattern": "deploy"},
                "commit": {"type": "commit", "hash": "abc"},
            })
        );
    }
}
