---
title: "Connect Bitbucket Cloud: the API token and its scopes"
nav: Connect Bitbucket
description: Create an Atlassian API token for Bitbucket Cloud. See which seven scopes Murdock needs and which two add pipelines and merge settings.
section: setup
order: 1
covers:
  - crates/core/src/forge/registry.rs
  - docs/permissions.md
  - crates/core/src/forge/expiry.rs
---

Murdock signs in to Bitbucket Cloud with an Atlassian API token and your account's email. The token needs seven scopes.

![Connecting Bitbucket: the account email, the token and the scopes it needs](../media/connect.webp)

## Create the token

1. Open [Atlassian's API tokens page](https://id.atlassian.com/manage-profile/security/api-tokens). **Create a token** in Murdock goes there.
2. Press **Create API token with scopes**. A token without scopes is refused.
3. Give it a name and an expiry date, and choose **Bitbucket**.
4. Tick the seven scopes below. **Copy scope names** copies their names for the search field. Add any optional scopes separately.
5. Copy the token. Atlassian shows it once.
6. Enter your Atlassian email in Murdock, paste the token and press **Connect**.

Atlassian's own steps are in [Create an API token](https://support.atlassian.com/bitbucket-cloud/docs/create-an-api-token/), checked 14 December 2026.

## The scopes

| Scope | Without it |
|---|---|
| `read:user:bitbucket` | Murdock does not know which pull requests are yours |
| `read:workspace:bitbucket` | no workspaces to pick from, and no teammates to ask for a review |
| `read:repository:bitbucket` | no repositories |
| `read:pullrequest:bitbucket` | no pull requests, comments, build results or merge checks |
| `write:pullrequest:bitbucket` | you can read but cannot comment, approve, open or merge |
| `read:pipeline:bitbucket` | no steps, log or failed tests of a build |
| `write:repository:bitbucket` | pictures stay on your computer and an HTML artifact goes up as its text, unless you [choose your own place](/docs/artifact-adapters); a stack merge waits for a new build where a branch requires passing builds ([Merge a stack](/docs/bitbucket/merge-a-stack)) |

`write:repository` also allows pushing code. Murdock never does that with a token: Git pushes the way it does in your terminal, by SSH or with its own credentials.

Two more are optional, and **Copy scope names** leaves them out:

| Scope | Adds |
|---|---|
| `write:pipeline:bitbucket` | starting a pipeline |
| `admin:repository:bitbucket` | the list of merge methods the repository allows |

The admin scope grants write access to repository settings. Murdock only reads them. Without that scope, Murdock offers all merge methods, including ones Bitbucket may refuse.

To do this in a terminal, run `murdock auth add bitbucket --email ada@example.com` and paste the token when it asks.

## Check your token

```sh
murdock auth
```

```text
work · bitbucket
  ✓ Read pull requests           read:pullrequest:bitbucket
  ✓ Read builds                  read:pullrequest:bitbucket
  · Approve                      write:pullrequest:bitbucket              not tried yet
  · CI logs                      read:pipeline:bitbucket                  not tried yet
```

If Bitbucket refuses an action, Murdock greys it out for that repository for an hour and tells you which scope to check.

```prompt Check my setup
Run `murdock doctor`, `murdock auth` and `murdock prs --limit 5` inside this repository. Give me one fix for each setup problem. Do not print or store any token.
```

## Where Murdock stores the token

[Installation and setup](/docs/start) covers token storage. On Linux without a Secret Service, the file is `~/.config/murdock/secrets.toml`.

Murdock sends the token to Bitbucket and nowhere else.

A refused action alone leaves the connection active. If Bitbucket returns 401 on a write, the app checks your account before marking the token expired.

## When it expires

Atlassian's tokens have an expiry date. When Bitbucket refuses yours, Murdock shows one message above the list for that connection, stops asking and shows your branches and pull requests as it last read them, with how long ago that was. Create a new token, press **Replace token** and paste it, then press **Save**. The rest of your setup stays.

A repository stays with the connection it was added through. If that connection is removed, or its token cannot be read, Murdock says so above the list and shows the repository's local branches. It never reads the repository with another account. Press **Sign in** there, or open the connection in Settings, where it shows as signed out, and paste its token. A removed one is added again under the same name.

## Bitbucket's hourly limit

Bitbucket allows [1,000 requests an hour](https://support.atlassian.com/bitbucket-cloud/docs/api-request-limits/) for most of its API, and more for larger paid workspaces. Checked 14 December 2026. Settings › Host requests shows what Murdock used.

## Approvals after a restack

With Bitbucket Premium, look at "Reset approvals when the source branch is modified" before you stack: a restack changes the branch. The same page has "Keep approvals if there is no change to the diff in the pull request", also Premium. [Stacked pull requests on Bitbucket Cloud](/docs/bitbucket/stacked-pull-requests) says more.

## Bitbucket Data Center

Murdock cannot connect to Bitbucket Data Center.
