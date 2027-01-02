---
title: Connect GitHub with a fine-grained personal access token
nav: Connect GitHub
description: Choose the GitHub repositories Murdock can see and the permissions it needs to review pull requests, read Actions logs and merge.
section: setup
order: 2
covers:
  - crates/core/src/forge/registry.rs
  - crates/core/src/forge/access.rs
  - crates/core/src/forge/github.rs
  - docs/permissions.md
---

To connect GitHub, give Murdock a fine-grained personal access token for the repositories you work on. For reviews, give Pull requests read and write access and Contents read access. To merge, Contents needs write access too.

## Create the token

1. Pick **GitHub** in Murdock and press **Create a token**. On [GitHub's fine-grained tokens page](https://github.com/settings/tokens?type=beta), click **Generate new token**.
2. Name the token and set an expiry date. Under **Resource owner**, pick the person or organisation that owns the repositories. A token covers one owner.
3. Under **Repository access**, choose **Only select repositories** and pick the repositories.
4. Add the permissions below and click **Generate token**.
5. Copy the token, paste it in Murdock and press **Connect**.

If your organisation requires approval, a pending token can only read public resources. [GitHub's token instructions](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/managing-your-personal-access-tokens) cover organisation policies.

## Repository permissions

Murdock lists these when you connect.

| Permission | Access | What you can do |
|---|---|---|
| Pull requests | Read and write | Read, open and review pull requests, change the target branch |
| Commit statuses | Read | See the status reported for a commit |
| Contents | Read and write | Read the repository's files, add pictures, merge a pull request and delete its branch. **Read** is enough to review without adding pictures |
| Actions | Read | Read workflow runs, jobs and logs |

Two more are optional. Your account also needs permission to do what they allow.

| Permission | Access | What it adds |
|---|---|---|
| Actions | Read and write | Rerun a workflow |
| Administration | Read | Read repository settings for merge rules |

To look up teammates in an organisation, add **Members** with **Read** under organisation permissions.

Pull request artifacts are new on GitHub, and GitHub does not yet say which permission they need. Murdock reads them after the change opens, and if GitHub refuses, the change says they could not be read.

Commit statuses and check runs are separate on GitHub. If GitHub refuses access to check runs, Murdock looks up Actions runs for the commit instead. That needs **Actions** read access. The log can be available even when failed-test annotations are missing.

See GitHub's [permission table](https://docs.github.com/en/rest/authentication/permissions-required-for-fine-grained-personal-access-tokens), [merge endpoint](https://docs.github.com/en/rest/pulls/pulls#merge-a-pull-request) and [check runs](https://docs.github.com/en/rest/checks/runs). Checked 14 December 2026.

To do this in a terminal, run `murdock auth add github` and paste the token when it asks.

## Check your token

```sh
murdock auth
```

**Not tried yet** means Murdock hasn't seen GitHub accept or refuse that action. A refusal greys out the button in that repository only, for an hour. A merge refused because of a protected branch is not greyed out. Check that the token includes the repository and has the permission the button names. After editing permissions on GitHub, save the connection again in Settings to clear the old refusal at once.

If GitHub says you reached a rate limit, wait until the limit resets. Your connection stays active.

## When the token expires

Murdock stops asking GitHub and shows your branches and pull requests as it last read them, with how long ago that was. Create a replacement for the same owner and repositories, press **Replace token** above the list and paste it, then press **Save**. [Installation and setup](/docs/start) covers where Murdock stores it.
