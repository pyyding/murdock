---
title: Read and review a pull request
nav: Review
description: "Read a pull request, filter files by kind and send comments together. Check failed builds and see what's holding up a merge."
section: using
order: 2
covers:
  - crates/core/src/review/pending.rs
  - crates/core/src/session/pending.rs
  - crates/core/src/forge/rules.rs
  - "docs/ui-flow.md#shortcuts"
---

Open a pull request to read the description and the diff. You can send line comments as you go or save them for one review, then decide whether to approve.

![A pull request with a harbor chart open beside its description: a ferry goes by, and two boards show which berths main and this branch call vacant](./media/window.webp)

**On Bitbucket:** [Review a large pull request on Bitbucket Cloud](/docs/bitbucket/large-pull-requests).

## Pictures, recordings and reports

Everything the pull request shows is in one place: its pictures, recordings, HTML and Markdown pages and files. Press **Artifacts**, or **A**, to open or close them beside the text, and drag the edge to make them wider. In the description a picture is one line; click it to see the picture large. In a narrow window an artifact fills the window, and Esc takes you back.

A recording plays where it is. Space plays or pauses it.

![A recording of two boards fills the window, paused, with the pull request’s two pictures and the recording below it](./media/recording.webp)

## Change the title or the description

Click a title or a description to edit it. A teammate's opens too, if your account may change it on the host. If somebody changed the text there while you were writing, both versions stay and you pick one. While the branch has commits you haven't pushed, the new text waits on your computer and goes out with the next push, so reviewers don't read about code they can't see. The page says so. Press **See what changed** to compare the two, or **Send now** if you only fixed a typo.

If somebody changed the text on the host after you wrote yours, nothing is overwritten. Press **Compare**, then **Use mine** or **Keep theirs**.

## Read the diff

The reviewers, the stack, linked Jira tasks and builds sit beside the description. Press **Code** to read the diff on a page of its own, with a file tree on the left. Esc takes you back to the description.

The **Files** tab beside the tree shows the whole repository with the change applied.

## Find a file or a line

Press **⌘K** (Ctrl+K on Linux) and type any part of a file's name. You can leave out dots and dashes: `packagejs` finds `package.json`. Add `:120` to open it at line 120. **Open file** lists only files, the ones you read last first, then the files the change touches. Press Enter on the empty list to go back to the file before.

Press **⇧⌘F** (Ctrl+Shift+F on Linux) to search the text of every file. Exact matches come first. Below them, `dockercom` also finds `docker-compose`.

## Look into a repository

Press **⌘K**, type the repository's name and press Enter. Its page has the file tree, the README, the newest pull requests and the newest tags, with **View all** for the rest. Click a file to read it.

Press **Tab** instead of Enter to look for a file inside that repository without leaving the box. The last row searches the text of every file.

The page shows the main branch as your computer last fetched it, so you can read it whatever you have checked out.

## Files by kind

Hover over the line count in the header to see how many lines changed in code, tests, evals, docs, config and generated files. Click a kind to see only those files.

## Send comments now or together

Press the **+** beside a line. For several lines, drag over them, or press one and hold Shift while you press the other end. You have two ways to send:

- **Post now.** The comment is on the host as soon as you send it.
- **Start review.** It waits on your computer. Use **Add to review** for the next one.

Saved comments survive a restart. **Submit review** shows them all, takes a summary, and lets you approve or request changes in the same step. Use **Choose lines** to move a comment that no longer matches the code. The last button says what it sends, for example **Approve and send summary**. If a review stops partway through, try again to send only what remains.

If a comment of yours says something else on the host by the time you save an edit, the newer text stays. You see it, and saving again replaces it. From the command line, a comment that was never printed on this computer is shown first, and the same command again saves yours.

If somebody pushes before you send, nothing goes out: Murdock says who pushed, marks the new commits and asks you to choose your verdict again.

**Approve** is one click when you have nothing saved. To approve with a summary or to request changes when nothing is saved, open the **⋮** menu at the top. You can request changes only on someone else’s pull request. The same menu then offers to withdraw the request. On GitLab you can approve or leave comments. Murdock cannot request changes there.

What you type is kept. Press Esc, open another change or quit, and your words wait on the same line as a draft. Press **Resume** to go on. If you sign in with another account, it has its own drafts and saved comments, and does not see yours.

Paste a screenshot into a comment and it goes up when you send the comment. There is nothing to set up. GitHub and GitLab take the picture themselves, and on Bitbucket it goes to the repository's Downloads. You can choose [your own place](/docs/artifact-adapters) instead.

A Mermaid diagram in a description or a comment is drawn where it stands.

![A description with a flowchart: a berth is vacant only once its circuit has been open for 12 seconds](./media/diagram.webp)

Bitbucket shows such a diagram as code, so there Murdock attaches it to the pull request as a picture, if your [artifact adapter](/docs/artifact-adapters) can attach files, and leaves one line of text in its place.

Every conversation on the change is listed under the description. Beside the code, **Threads** opens the same list. You can show only the open, new or resolved ones. **Shift+N** and **Shift+P** take you to the next and previous open thread, whichever file it is in. Comments that came since you last looked are marked **New**.

Deleted a comment by mistake? Press **Undo** within 5 seconds.

## Why a build failed

The builds are listed beside the description. Open one for its steps, its log and the tests that failed. For logs, your token needs the [`read:pipeline:bitbucket` scope](/docs/connect/bitbucket) on Bitbucket Cloud, Actions read access on [GitHub](/docs/connect/github), or Pipeline and Job read access on [GitLab](/docs/connect/gitlab).

The same from a terminal:

```sh
murdock builds 144 --log --tests
```

## What a merge still needs

**Merge** shows which branches will merge, along with builds, approvals and open threads. If your token can read the host's merge rules, Murdock lists any you still need to meet.

```text
✓ Open
… Needs 2 approvals, has 1
✓ Required builds passed
✗ Open threads have to be resolved
```

**Waiting** means nothing is wrong: an approval is missing, a build is still running, it is not in the merge queue yet, or somebody else has the right to merge. **Blocked** means somebody has to fix something first, such as a conflict, a failed build or a request for changes.

If an earlier commit was built but the newest one wasn’t, Murdock says “No build yet for the newest commit” and **Merge** is off. If no build has started three minutes after the push, or Murdock can’t read the builds, it tells you which and offers **Merge anyway**. A commit that says to skip CI merges as usual. Where your host merges over a build that still runs, the merge card says “1 build is still running” and you decide. `murdock merge` stops there. The page’s build list shows only the builds of the newest commit.

After you approve, resolve a thread or mark a draft as ready, Murdock asks the host again. Until it answers, the list says it is being checked and **Merge** waits.

If the host accepts a merge but hasn’t finished it, Murdock tells you it may still merge and keeps the page open. Check the host before merging again. Murdock looks again by itself, and tells you once the host shows it merged or refused. If the host never got it, **Ask again** looks first, then asks once more.

On GitLab you can also leave a merge to the host until the builds pass. An external status check that has not answered is listed by name and is no build, so Murdock does not offer to wait for it. Murdock does not offer that on Bitbucket or GitHub.

## Jump to a declaration

Hold ⌘ (Ctrl on Linux) and click a name. A card shows its declaration with the comment above it, even in a file outside the diff. Murdock matches names in the syntax tree, so a common name can have several candidates. The card lists them with the reason for each.

### Exact ⌘-click

Murdock can also ask the language’s own tool, which knows the declaration that is meant. The one you have on your computer comes first: Murdock knows the usual ones for over a hundred languages, such as `ty` for Python or `clangd` for C++, and finds them in your `PATH`. For TypeScript, JavaScript, Angular templates, Java, Go, Rust and C# it fetches one if you have none, or if yours does not work.

You turn it on once for each repository. A small card asks when you open its code, where the tool or a download for your system is there. **Not now** ends that question for the repository. You can also turn it on from the card of a name that was not found, in **Settings › Repositories**, or with `murdock packs allow` in the repository. Your yes counts for every language in it. Until then Murdock downloads and starts none of these tools.

If none is there, the card names the one that would help. Murdock does not install it. If yours fails, the card says why, in the tool’s own words where it has any.

A tool that [your agent named](/docs/add-a-language#have-your-agent-teach-it) for a language of your own is asked about by itself, with what it starts.

**The tool may run the project’s code as you, with your files and sign-ins, now and in later pull requests. It may write files into the project.** Many languages can only be read by running the project’s build. So say yes only for code you trust. If the repository lies inside the checkout of another one, one yes counts for both, because builds read the folders above too. The card and the button name both.

Your own setup is used, such as the Go or Rust you have installed and the sign-in in your Maven settings. If the toolchain or the version your project asks for is missing, the card names it and Murdock keeps matching names. It never installs a language or a version of one, and never changes a lock file. Without a `Cargo.lock` that fits, names from Rust libraries are not found until you build the project.

To take it back, turn off the switch in **Settings › Repositories** or run `murdock packs forget`. The tools of that repository stop. Below the list stand the ones that no switch above shows, with **Turn off**.

## Keyboard shortcuts

| Key | Does |
|---|---|
| `home` `end` | first or last row of a list, or the ends of the page or the code |
| `page up` `page down` | a page of any of them |
| `space` `shift-space` | on through the text of a page, or back up |
| `]` `[` | next or previous file |
| `l` `h` | the same, where a bracket takes two keys |
| `n` `p` | next or previous change in the file |
| `↓` `↑` | next or previous line of the code, with `shift` to pick several |
| `c` | comment on that line, on the picked ones, or on the pull request |
| `tab` | the tree, then the code and back |
| `enter` | in the tree, fold a folder or go into the file's code |
| `←` `→` | in the tree, out of a folder or into it |
| `shift-tab` | the file tabs: `←` `→` go along them, `space` takes one to move it. Again: **Changes** and **Files** |
| `e` `shift-e` | more lines below or above |
| `shift-x` | the whole file |
| `a` | open or close the artifacts of the pull request |
| `i` | [stack merge help](/docs/stacks#merge) when **Set up** is available |
| `?` | every key |

⌘1 is the list, ⌘2 to ⌘8 are your tabs, ⌘9 is the last one, and ⌘, opens Settings. On Linux hold Ctrl instead.

You can change them under `[keys]` in `~/.config/murdock/config.toml`:

```toml
[keys]
next-file = "j"
prev-file = "k"
```

## Limits

- It has no button for a code suggestion that the author can apply.
- It does not show who else is reading.
