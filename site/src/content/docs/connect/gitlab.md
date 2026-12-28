---
title: Connect GitLab with a personal access token
nav: Connect GitLab
description: Pick your GitLab group and set permissions for merge requests, comments and pipelines. See why Project needs read access in two places.
section: setup
order: 3
covers:
  - crates/core/src/forge/registry.rs
  - crates/core/src/forge/access.rs
  - crates/core/src/forge/gitlab.rs
  - crates/desktop/src/app/onboarding.rs
  - crates/desktop/src/settings/connection.rs
  - docs/permissions.md
---

To connect GitLab, create a fine-grained personal access token and select your group. Give **Project** read access under both **Group and project** and **User**. The second lets Murdock list the projects you belong to.

## Create the token

1. Pick **GitLab** in Murdock and press **Create a token**. On [GitLab's personal access tokens page](https://gitlab.com/-/user_settings/personal_access_tokens), choose **Generate token** › **Fine-grained token**.
2. Enter a name, description and expiry date.
3. Under **Group and project access**, choose the group that owns the projects.
4. Under **Add resource permissions**, fill in both tabs below. Use **Copy scope names** during setup or **Copy permissions** in Settings for the full list.
5. Press **Generate token**. Copy it before leaving the page, paste it in Murdock and press **Connect**.

If your group allows legacy personal access tokens, the `api` scope also works. It gives broad read and write access to the API. A fine-grained token lets you limit access to the work you do.

## Group and project

These are the permissions Murdock lists for the full set of actions. For example, you can leave out **Merge** if you only review.

| Resource | Permissions |
|---|---|
| Group, Project, Repository, Commit | Read |
| Code | Download, Push |
| Branch | Read, Create, Delete |
| Merge Request | Read, Create, Update, Delete, Approve, Merge, Subscribe |
| Approval Rule, Label, Member | Read |
| Work Item | Read, Create, Update, Delete |
| Markdown Upload | Create, Read |
| Pipeline | Read, Create, Update |
| Job | Read, Run |

GitLab puts some comment permissions under **Work Item**. Deleting a note can require **Work Item** › **Delete**. To read build logs, give both **Pipeline** and **Job** read access.

## User

Give **Read** access to **User**, **Project**, **Personal Access Token**, **Merge Request** and **Work Item**.

See GitLab's [token instructions](https://docs.gitlab.com/auth/tokens/fine_grained_access_tokens/), [REST permissions](https://docs.gitlab.com/auth/tokens/fine_grained_access_tokens_rest/), [Git permissions](https://docs.gitlab.com/auth/tokens/fine_grained_access_tokens_other/) and [legacy scopes](https://docs.gitlab.com/security/tokens/access_token_scopes/). Checked 14 December 2026.

To do this in a terminal, run `murdock auth add gitlab` and paste the token when it asks.

## Check your token

```sh
murdock auth
```

If GitLab refuses every project request, check the group you selected first. If one action fails, look for the missing permission in GitLab's reply, and check your role in that project. The button is greyed out in that project only, for an hour. A merge refused because of a protected branch is not greyed out. Save the connection again in Settings after changing permissions to clear it at once.

GitLab may refuse an approval on your own merge request. If your token still works, you can keep reading and reviewing other changes.

## When the token expires

GitLab tokens expire at midnight UTC on the expiry date. Murdock then stops asking GitLab and shows your branches and merge requests as it last read them, with how long ago that was. Create a replacement, press **Replace token** above the list and paste it, then press **Save**. [Installation and setup](/docs/start) covers where Murdock stores it.
