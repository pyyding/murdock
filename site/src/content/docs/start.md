---
title: Install Murdock and open your first pull request
nav: Install
description: How to set up Murdock on macOS or Linux, connect a host with a token, choose repositories and open a pull request.
section: start
order: 2
downloads: true
covers:
  - "docs/reports.md#feedback"
  - "docs/reports.md#crashes"
  - "docs/release.md#linux"
  - crates/desktop/src/app/onboarding.rs
  - crates/desktop/src/cli/doctor.rs
---

Install Murdock on macOS or Linux, sign in with a token and pick the repositories to include in your pull request list. You need `git` on your path.

## Install

**macOS.** Open the disk image and drag Murdock to Applications. The same download works on Apple silicon and Intel Macs, with macOS 13 or later. For the `murdock` command, link to the app's own copy:

```sh
mkdir -p ~/.local/bin
ln -sfn /Applications/Murdock.app/Contents/MacOS/Murdock ~/.local/bin/murdock
```

If your terminal does not find `murdock`, add `~/.local/bin` to your `PATH`.

**Linux.** The download is for x86-64. In the folder it went to, unpack it and run its installer:

```sh
tar xzf murdock-*-linux-x86_64.tar.gz
./murdock/install.sh
```

It puts the app in `~/.local/opt/murdock`, an entry in your launcher and the command at `~/.local/bin/murdock`. Add `~/.local/bin` to your `PATH` if the installer asks. Murdock needs glibc 2.35 or later, which Ubuntu has had since 22.04. HTML pages that agents attach to pull requests open inside the app if your system has the parts for it. **Settings › Artifacts** says whether it does, and gives the command that installs what is missing.

**Check the download first**, if you like. Each release on GitHub carries `SHA256SUMS` and `SHA256SUMS.minisig`. Put both beside the file you downloaded, install [minisign](https://jedisct1.github.io/minisign/) and run:

```sh
minisign -Vm SHA256SUMS -P RWT+Icrr9ixOhPRaomPJML7OpuiF20vXoSeIfIw5rkQ6CQc22GRJexab
shasum -a 256 -c --ignore-missing SHA256SUMS
```

The first line says whether the list is ours, the second whether your file is the one on it.

## Connect

The first time you open Murdock, it asks where your code lives.

![The host picker with the email and token fields for Bitbucket Cloud](./media/connect.webp)

To try it without an account, press **Open a local repository** to go to Settings › Repositories. Enter the path of a clone, press **Add**, then **Open** beside its name.

If you close setup, the empty list offers **Connect an account** and **Open a local repository**.

Pick your host and press **Create a token**. Choose the permissions for what you want to do, then paste the token in Murdock and press **Connect**.

- [Bitbucket Cloud](/docs/connect/bitbucket) needs your Atlassian email and a scoped API token.
- [GitHub](/docs/connect/github) needs a personal access token for the repositories you pick.
- [GitLab](/docs/connect/gitlab) needs a personal access token with access to your group.

Murdock stores the token in Keychain on macOS or the Secret Service on Linux. Without a Secret Service, it uses a file only you can read. Run `murdock secrets` to see which store is in use.

### From another computer

If Murdock is set up on another computer of yours, press **Bring it over from another computer** instead. Both computers need [Tailscale](https://tailscale.com), signed in as you, and Murdock open on the old one. Pick the computer, check that both show the same number, and press **Send** on the old one.

Your accounts with their tokens, your repositories and your settings come over, and Murdock finds the clones that are already here. If a command comes with them, such as an editor's or a check's, Murdock shows it and asks before it saves. Code and folders do not, nor do your SSH keys, so set up git on the new computer before you push. Later on, the same is under **Settings › Add a connection**, or `murdock bring` in a terminal. There you can also stop your other computers from asking.

## Pick your repositories

Murdock shows the repositories you worked in lately, then the ones cloned on this computer, then the rest your account can see. Tick as many as you want, or type part of a name to find another, and press **Add**. Your pull requests are there at once. A repository that takes longer comes in by itself, and Murdock says so if one could not be read.

With Bitbucket connected, a line under the list says where the pictures you add will go. Press **Change** to turn that off or choose [your own place](/docs/artifact-adapters).

Is a clone somewhere Murdock did not look? Press **Look in another folder**. To add more repositories later, open Settings › Repositories.

Murdock colours 278 languages from the start, with nothing for you to do or download. [Add a language](/docs/add-a-language) is for one that stays plain.

You can read and review a pull request without a clone. You need one to stack, restack and push, and to follow a name in the code. Without one, the card on a name offers **Choose its folder**, for a clone you have, and **Clone**.

## Set up your coding agent

Under your list is a prompt for Claude Code, Codex or another coding agent. **See what it does** says what you get, what it changes and how to undo it. Press **Copy prompt** and paste it into your agent in any folder. Your agent shows you a plan. Once you agree, each change it finishes goes up as a draft pull request, or stays local if you prefer. [Set up your coding agent](/docs/agent-setup) has the details. Close the line if you do not use an agent. The prompt and the explanation stay in Settings › Agents.

## Or set up from a terminal

```sh
murdock auth add github
murdock repos search foghorn
murdock clone baltic-marina-guild/foghorn-sync
```

The first command says where to create the token and asks for it. Use `gitlab`, or `bitbucket` with `--email`, for the other hosts. `murdock repos` then lists what you added and what is missing.

## Open a pull request

GitLab calls a pull request a *merge request*. The same list shows all three hosts. Click a row to read the description and the changed files. Press `?` for keyboard shortcuts.

## Check your setup

Run this inside a clone. If a check fails, the same line tells you what to do.

```sh
murdock doctor
```

```text
✓ config      1 connection
✓ branch      debounce-cleat-disconnects, trunk is main
✓ origin      answers; main is up to date
✓ host        bitbucket reads baltic-marina-guild/foghorn-sync: 4 open pull requests
✓ stack       4 branches tracked
```

```prompt Check my setup
Run `murdock doctor`, `murdock auth` and `murdock prs --limit 5` inside this repository. Give me one fix for each setup problem. Do not print or store any token.
```

## Report a problem or an idea

Open **Settings › Feedback** and choose **Report on GitHub** or **Suggest on GitHub**. A new issue opens in your browser with the version and your system filled in. An issue is public, so leave out private names. `murdock feedback "The list jumps"` does the same from a terminal.

After a crash, the app shows you a report the next time it starts and asks whether to open an issue with it. Your name, tokens, paths, addresses and repository names are taken out first, but it can miss one: read the report before you submit it. You can turn this off in **Settings › Feedback**.

Next: [make a stack](/docs/stacks), or [read a pull request](/docs/review).
