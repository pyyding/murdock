# What the hosts do that their documentation does not say

Learned by asking them. The code is `crates/core/src/forge/`. What a merge takes is in `merge-rules.md`,
and what a token may do is in `permissions.md`.

## All of them

- A mention is the host's handle (`Member::handle`). A name typed as words notifies nobody.
- Squash merges cannot be seen from git. Ask the host whether the pull request merged.
- What went to a branch that was deleted: GitHub moves it, GitLab moves four, Bitbucket leaves it (below). They
  move it to where that branch was merged, which may not be the branch under it here. Sync puts that right only
  where the merged branch is gone and the host is one that moves them: else a person did it.
- A fork's branch may have the name of one here. A lookup by branch never gives a stranger's.

## Bitbucket Cloud

- About 1000 signed-in calls an hour for each person. Cache, never poll hard.
- An API token signs in with the account's email. Without `read:workspace`, `/workspaces` answers 404, not
  403.
- A merge answers 200, or 202 with a `Location` to ask until it is done. 202 is also how a
  [merge queue](https://www.atlassian.com/blog/bitbucket/merge-queue-apis-now-available-in-bitbucket-cloud)
  takes one. Still pending after the last ask is not merged. A task that says `FAILED`, or a 4xx to the
  ask, is Bitbucket's no ("If the merge task failed, an error will be returned",
  [API description](https://api.bitbucket.org/swagger.json)).
- The merge call takes no commit and no branch to go to. Murdock reads both, and that it is open and no draft, right
  before it asks, so what changes between that read and the call is merged, and the report says so afterwards
  ("merged at X, not at Y as planned"). GitHub and GitLab take the commit (`sha`) and refuse another, but not the
  branch to go to.
- A second merge request for one in a merge queue answers 202 with the same link (API description). For one
  that still runs outside a queue nothing is documented. GitHub answers 409 or `enqueued`, and GitLab lets
  one merge of a merge request run at a time.
- It takes `git push --atomic`, as each stack is sent: it advertises `atomic` (asked with a dry run on a real
  repository, 2026-12-19).
- It moves no pull request off a branch that is deleted ([BCLOUD-12090](https://jira.atlassian.com/browse/BCLOUD-12090),
  "Won't Fix"). One report says it closed such a pull request, which nobody here has seen.
- There is no call to set one reviewer: the whole list is sent.
- A pull request carries no mergeable flag. Whether it conflicts is worked out with `git merge-tree`.
- A pending comment can be made but no call publishes it, so a review under way is kept on this machine.
- `source_commit` is some seconds behind a push. Where `origin/<source>` already has more, that is the head.
- An open task blocks the merge. There are no labels, no assignees and no search for people.
- The repository setting "reset approvals on source branch change" makes every restack drop approvals.
- A pull request made by a call does not get the default reviewers, whatever the API page says
  (BCLOUD-23871), so one taken off does not come back. Murdock reads `effective-default-reviewers`, which
  takes in the project's, and sends them in the call that opens it. It refuses a whole list, and the pull
  request with it, for one it will not take (the author, or an account that is not active, BCLOUD-20266). It
  is then opened without them and each is asked alone, beside the ones it has.
- A decline takes the reason as `message`. The published description of the call does not name that, but it was taken
  on a test repository (2026-12-30). It does name `reason`, "Explains why a pull request was declined", and `closed_by`, which any read of the pull
  request has. Where the answer has another `reason` than what was sent, that is left as a comment.
- `destination.commit` of a merged pull request is where its destination stood just before the merge, or an older
  commit of it. Seen 2026-12-23 in eight merged ones of one public repository, none known to be a fast-forwarded
  stack, and not documented. So it never overrules what was read here, but where it is the later of the two.
- An author's approval of their own pull request counts for no rule, says
  [Atlassian's support](https://community.atlassian.com/t5/Bitbucket-questions/Creator-of-PR-is-allowed-to-self-approve-and-merge-if-requires-1/qaq-p/1210401),
  and whether the call is taken is not tried here. So it is not offered (`authors_approve`).
- It tells the reviewers of a draft once it is marked ready, not before.
- It asks no reviewer again. A head dated after the last thing a reviewer did counts as asking. The list dates
  it on request (`fields`), in the same call: about 0.4 s more for a full page of 50 (2026-12-18).
- A picture's caption is `data-caption='…'` in the `{: … }` after it. As its own editor writes it,
  `& < > "` are the entities `&amp; &lt; &gt; &quot;`, and `'` and markdown punctuation are `&#N;`
  (read from that editor's markdown transformer, not yet from a live page). The value is markdown,
  and moves to another host's form as markdown: a link stays a link. That block never goes to another host. `crates/core/src/artifact_files/caption.rs`.
- Its pages draw no Mermaid: a fence of it is shown as code. `docs/diagrams.md` says what is sent instead.

## Words that skip CI

Read in the newest commit's message. Bitbucket: `[skip ci]` or `[ci skip]`, in the first 200 characters. GitLab: the
same two, in any case ([docs](https://docs.gitlab.com/ci/pipelines/#skip-a-pipeline)); it then lists a pipeline that is
`skipped`. GitHub: those two, `[no ci]`, `[skip actions]` and `[actions skip]`
([docs](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/skip-workflow-runs)).

## GitHub

- It lists the builds of one commit at a time. Whether an earlier one of a pull request had any is asked in GraphQL, of
  its commits and of those a force push went over. Not tried on a real repository.
- Approving or requesting changes on your own pull request is refused.
- Setting draft and resolving threads have only GraphQL calls.
- Closing one takes no reason, so it is a comment right before. Who closed it is `closed_by` of its issue, not of the
  pull request itself.
- A reviewer who has submitted a review can be neither asked again by the list nor removed. One who is asked
  again is in `requested_reviewers` while their last verdict still stands.
- It has no default reviewers. It asks the owners in `CODEOWNERS` by itself, also on a pull request made by a
  call, and on a draft once it is ready. The call that opens one takes no reviewers, so they are added after.
- Somebody added by hand to a draft is told at once (only users say so, community discussion 10409).
- When a merged pull request's branch is deleted, every open one that goes to it is
  [moved](https://docs.github.com/en/pull-requests/how-tos/merge-and-close-pull-requests/merging-a-pull-request)
  to the base of the merged one. Not tried here on a real repository.
- The call that deletes a branch takes no commit. The GraphQL `updateRefs` does: a `beforeOid`, and an `afterOid` of
  zeros deletes it ([mutation](https://docs.github.com/en/graphql/reference/mutations#updaterefs)). A merged branch is
  deleted that way. Not tried on a real repository.
- **A merged branch stays while an open pull request goes to it.** Whether `updateRefs` moves what goes there, like a
  delete on the page does, or closes it, is documented nowhere and not tried. So it is asked just before what still
  goes to the branch, and deleted only when nothing does: the sync after the merge moves mine first. A teammate's keeps
  the branch, and the plan says so. Bitbucket and GitLab delete it in the merge itself.
- **Automatically delete head branches** is a setting of the repository, and deletes each branch that merges whatever the
  merge asks for. GraphQL has it as `repository.deleteBranchOnMerge`
  ([object](https://docs.github.com/en/graphql/reference/objects#repository)), asked when a person keeps a branch. Not tried.
- Changing the base of a linked pull request first calls [unstack](https://docs.github.com/en/rest/pulls/stacks).
  That releases every unlocked, unmerged pull request in the group. Queued or merging ones can stay linked.
- A stack takes pull requests on top only, and no call takes one out: a stack that runs through a base
  is dissolved by a person (`gh stack unstack N`) and linked again. A push, a rename and a fold link only what
  their plan names, and only a stack they change something of (`stack/links.rs`).
- The order of a stack's `pull_requests` is not documented. Each one is put on the one whose branch it names
  as its base. A stack that is no single line is refused.
- [`merge-async`](https://docs.github.com/en/rest/pulls/pulls#merge-a-pull-request-asynchronously) answers
  202 for a merge it runs in the background, 409 while another runs, and `enqueued` for a merge queue. None
  of them is merged. Rules are judged when the merge runs: a refusal comes as `failed` while polling.
- A merged member of a stack keeps the branch under it as its `base.ref`, with `merged: true` and no
  `merge_commit_sha`. Where it landed is `stack.base.ref`, on the pull request and on the stack. Read
  2026-12-19 off a stack of two GitHub merged, not documented:
  [stack 580](https://api.github.com/repos/github/gh-stack/stacks/580),
  [#578](https://api.github.com/repos/github/gh-stack/pulls/578) and
  [#579](https://api.github.com/repos/github/gh-stack/pulls/579). It counts as landed only where its
  stack's base is the plan's and its head the commit that was read.
- Pictures and recordings: `POST https://uploads.github.com/user-attachments/assets?name=…&content_type=…&repository_id=N`
  with the bytes as the body answers `{"url"}`. It is not in the REST docs; `gh` uses it. It wants write access (404 without),
  takes images and videos only, is not on Enterprise Server, says no to some tokens, and nothing sent can be deleted.
  A fine-grained token with Contents write works (2027-01-02, a private repository). Murdock sends one only with the text
  that has it, and keeps a refusal of the account or the token for an hour (`permissions.md`, Add pictures). Never commit
  a picture to the repository instead.
- There is no caption. A title shows only on hover and is no caption, so a caption is an emphasised
  line joined under the picture by a `\` line break, with a blank line after it: words straight under
  it would join its line. GitLab is the same, also after its `{width=…}` block; an `<img>` takes the
  same line. A picture among words takes none.

## GitLab

- The id is the `iid`, and a project is its whole path, URL-encoded, however many groups deep.
- A merge that deletes the branch itself
  [moves up to four](https://docs.gitlab.com/user/project/merge_requests/) open merge requests that go to it, to the
  target of the merged one. A branch deleted later moves none. Seen 2026-12-22.
- A merge says each time whether it deletes the branch (`should_remove_source_branch`). A `false` outweighs what the
  project ticks for new merge requests: read in its code, not tried.
- Right after a push the newest pipeline of a merge request is still the one of the commit before. A
  [merged results pipeline](https://docs.gitlab.com/ci/pipelines/merged_results_pipelines/) names a commit that is on
  neither branch: the head is its second parent (read in the documentation and GitLab's code, not seen).
- It answers 200 to a new target for a merge request that merged, and leaves the target as it was (seen
  2026-12-22). The adapter reads it again after a move or a close, and refuses where it did not happen.
- One that was squashed and then merged has both `squash_commit_sha` and `merge_commit_sha`, and a tag is as often on
  the second.
- It calls a merge request merged once its head is in the target, so a folded one can end merged and not closed.
- Closing one takes no reason, so it is a comment right before. Who closed it is `closed_by`.
- A new target takes the approvals away where the project is set to reset them.
- A draft is the `Draft:` at the start of the title. There is no request for changes and there are no tasks.
- Asking a reviewer again takes their verdict back. New commits do not, and no list says when it was given.
- It has no default reviewers. A project can assign the code owners by itself (Premium), but not to a draft or
  to one that has a reviewer. It leaves out a reviewer it will not take and answers as if all were well.
- A reviewer of a draft is told at once: `todo_service.rb` and `notification_service.rb` never look at the draft.
- It answers **401** to an approval it will not take, such as an author's own. The token is fine: do not
  expire the connection.
- A line comment on an unchanged line needs both line numbers, a renamed file both names, and a range a
  `line_range`, all read from `raw_diffs`. A wrong one is a 400, or a 500 that posts anyway.
- Publishing a review's drafts answers 204 also when it left out one it could not place
  (`line_code: null`). Refuse such a draft when it is made.
- A fine-grained token needs the group picked under *Group and project access*, or every project call is a
  403. Notes are under **Work Item**.

## Jira Cloud

- Read keys with `issue/bulkfetch`. JQL `key in (…)` fails whole on one unknown key.
- A scoped token is taken only at `api.atlassian.com/ex/jira/<cloudId>`, a classic one only at the site.
