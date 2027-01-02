# Artifacts

An **artifact** is any file that goes with a change: a picture, a recording, a page, a report, a CSV. It is in one of
two places, and `murdock artifact` and the change's page show both in one list, those on the pull request first:

- **Kept here** (`review/kept_files.rs`): filed with the branch on this computer, and named by its number. `artifact add`
  keeps one. A picture or a recording goes up with the description that shows it.
- **On the pull request** (`forge/artifacts.rs`): a Markdown or HTML document with a name, for the people reviewing. It
  says which commit it describes, who wrote it and when it changed. `artifact publish` puts one there.

A name is never all digits, so `artifact show` and a link's `#artifact=` take either.

**The lists are in `murdock/assets/BRANCH.json`** in the repository's git folder, an older name that stays: what was kept
under it is read where it is, and nothing is moved.

**An `.html` or `.md` file kept here is shown as a published one is**: the same tile, the same page in the panel
behind the same walls, the same reading (`ShownArtifact::kept`). Its file is read when it is opened, up to 8 MB, and
nothing is sent. What the page may have is that file alone: pictures and scripts that lay beside it were not kept with it
and are missing, where `artifact publish` puts its pictures inside. Only a file kept here is read from the disk: an
address the host gives is one of the web's or an attachment's (`page_file`).

**Any other file that holds a text opens in the panel too** (`detail/artifacts/lined.rs`): a log, a JSON file, code. It
is told by its first bytes and not by its ending, so a file of an unknown kind opens and a binary one keeps the button
for the system's app. It is drawn in the code view's letters and colours, its lines wrap to the panel, and what tells a
terminal its colours is left out. The limit is the same 8 MB. `.csv`
and `.tsv` are tables.

**Only the text shown large is held whole** (`looked.rs`): the tiles hold how each begins, and closing it or leaving the
page lets the rest go. Until all of it is read, Select all takes nothing. Its file is looked at every two seconds, and
what was written to it is read again whole. One that is written to while it is read is read until it stands still, or
says that it could not be.

## Where they live

| Host | An artifact is | Versions |
|---|---|---|
| GitHub | its own pull request artifact (`/pulls/{n}/artifacts`, public preview since 2026-12-15) | every one kept by GitHub |
| Bitbucket, GitLab | one general comment per author and name, written in the host's markdown and edited in place | the latest only |

On GitHub a change's artifacts are read beside its page, so they never hold it up. Ones that come later wait behind
the strip's **Artifacts** button and move nothing on the page. A host that
refuses the read (the preview off, an older server) shows none, the **Artifacts** button says they could not
be read, and the change works as before. The phone reads them beside the change, and waits five seconds at most.

Elsewhere a comment is an artifact when its last line is Murdock's marker:

```
**Artifact · Perf report** · at `abc1234`

…the markdown…

_Murdock artifact `Perf report` · abc1234…the full commit_
```

An HTML artifact's comment says where its page is, `[Open the page](…)`, with `HTML artifact` in the marker.
Where the page is an attachment of the pull request, which on Bitbucket has no address, that line is plain
words instead: ``Page: `NAME-hash.html` (in Attachments)``. Murdock finds the file by that name. The page's text
is in the comment only where no file could go up. No page text, chart text or link ever goes in the description.
The page goes up as `NAME.html` the first way that takes it (`docs/artifact-adapters.md`). If none does,
the comment holds the text alone and `artifact publish` says so. A
teammate without Murdock reads the comment as it is, and the link opens the page. Murdock reads
artifacts out of the comments it has already fetched, so they cost no extra request. A page link is
read only when it is an `https://` or `http://` address.

**That comment is no thread.** Nobody waits for an answer to it, so the page, its count of threads, the phone and
`murdock comments` leave it out. Once somebody answers it, it is a talk like any
other, and so is one whose artifact is not listed (`artifacts::announces`).

An artifact belongs to whoever wrote its comment. Two people can each have one of the same name, and
both show, each with its author. `artifact publish` edits only a comment of yours, and posts a new one
when the name is someone else's. On GitHub, where a name holds one artifact with versions, putting
yours over a teammate's asks first. `artifact unpublish` deletes every comment of yours with that name and
never another person's, and their page: this account's attachment, or the file in the repository's
Downloads. An attachment goes first, so where the adapter cannot be reached nothing is removed.

**Nothing is left behind.** After `artifact publish`, and with `artifact unpublish`, this account's attachments are read,
and those made of an artifact of this name that no comment of this account's names are taken off: a page whose
comment never came, or one a failed replace left. `artifact unpublish` and a replace name them in their plan.
`murdock artifact storage attachments PR` lists what is attached, and whose it is. One the host names no uploader of is
never taken off.

Names follow GitHub's rule on every host: letters, digits, spaces, `.`, `-` and `_`, starting with a
letter or digit, at most 231 characters, and not all digits.

## Putting one up

```sh
murdock artifact publish report.html             # named `report`, at the pull request's head
murdock artifact publish perf.md --name "Perf report"
murdock artifact list                            # each with its commit, then what is kept here
murdock artifact show "Perf report"              # as it reads; a page as its text
murdock artifact unpublish "Perf report"         # asks first: GitHub drops every version
murdock artifact setup                           # how pages open in the app on this system
```

- **Pictures beside a page** (`<img src="shot.png">`) go inside it as `data:` addresses, so the page
  needs nothing else wherever it opens.
- **Pictures beside a Markdown file** go up first, where any picture of the connection goes (`docs/artifact-adapters.md`).
  If one does not, nothing is sent: make it a page instead, which carries its pictures inside.
  Only the person's own pictures and recordings go, by what each file holds, and none from a quote. Any other file
  stops the artifact where it is written by a whole path (`/…`, `~/…`, `file://…`), as one that is not there does. A
  relative path stays as it is written. `--dry-run` names
  those that would go up.
- Publishing a name again replaces it. On GitHub that adds a version. Elsewhere it edits the same
  comment, which keeps no earlier version, so `artifact publish` prints its plan and waits for a yes
  (exit 3, then `--yes=CODE`). The plan names the file and what it says, so a yes covers those words
  and not a file written again since. `--commit` takes any revision and sends its full SHA.
- The comment is checked to read back as the artifact before it is sent.

## On its tile

**An HTML artifact's tile shows a picture of the page** (`artifact_page/still.rs`, `detail/artifacts/pages.rs`). The
page is started as when it is opened, by the same engine behind the same walls and with no network, 960 points wide,
and is stopped once nothing of it changed for 0.4 s, or after 3 s. That happens off the window's thread, one page at a time.

- **Drawn once.** The picture is kept by what the page says, in `pages/` of the cache folder. A page that names
  `color-scheme` has two, one for each look, and any other has one.
- **Nothing moves.** The tile has its size from the start. Until there is a picture it says **Web page** and what the
  page calls itself, and it stays so where there is no engine, or the page draws nothing or one colour only.
- **A page the host keeps is read for its tile**, where before it was read when it was opened. What gave no
  picture is tried again when the change is read again, after a minute at the earliest and later each time.
- **Nobody opened it**, so on macOS it plays no sound or film by itself; on Linux a page inside has no sound at all.
- **macOS** takes a snapshot of a web view that stands outside the window's edges. macOS 13 cannot shut the network off,
  so there the tile keeps its words.

## Showing a page

A press on an HTML artifact's tile shows it large and starts its page, made new for each run. It stops when the
panel closes or shows another artifact, and at Escape. Ended, and for one that is only shown first, the
panel has the page's text and **Show the page**. Large is the panel right of the pull request; in a window too
narrow for one the artifact fills it.

- **macOS:** the page runs inside the panel, in the system's WKWebView set up by the app itself
  (`app/artifact_page/inline.rs`) and shown through gpui's `NativeView`, so what is drawn after it
  (menus, tooltips) covers it. Its scripts run in WebKit's own web content process, which is the
  sandbox. The page lives only while the panel shows its artifact: hidden while the change is read
  again, stopped once no change is open. While the page has the keyboard every key is its own but
  Escape, which ends the page; ⌘C, ⌘V, ⌘X and ⌘A edit in the page.
- **Linux, with WPE WebKit 2.54 or later installed:** the page runs inside the panel too, drawn by a
  program of its own ("Inside the window on Linux", below). While it has the keyboard every key is its
  own but Escape.
- **Linux without it:** the panel shows the page's text, and **See Settings** opens Settings › Artifacts.
  The page runs in a window of its own, in a separate program, `murdock-page` (`crates/page`), started
  only then: WebKitGTK cannot draw into another program's window on Wayland, and in the app's own process
  it would have no sandbox of its own.

Murdock itself, the CLI and `serve` link no web engine on Linux, and on macOS only the system's
WebKit; a check step (`scripts/no-web-engine.sh`) keeps it so. Releases for Linux ship both page programs
in `bin/` beside the app.

**It has the window's look.** `prefers-color-scheme` answers dark in a dark theme and light in a light one, whatever the
system says, and changes with the theme while the page stays where it is. A page without dark colours is left as its
author made it. The phone's web view goes by the look the phone app has.

**No network until asked.** On Linux a page starts with no network at all, so no policy gap can
leak anything: the program starts a copy of itself in a network namespace of its own (bubblewrap)
and waits on it, so the copy ends with it, where there is no interface but a loopback that is down,
and refuses to run if it finds another. Resource hints, `<a ping>`, DNS lookups and TLS names never
leave. An empty network does not cut a service that listens on a file and goes to the network for others, so the
window of its own also starts with a `/run` that has only the person's folder and a few more (`OF_RUN`), looks
machine names up in files alone, and does not ask the desktop's proxy service; the panel's page has none of
these in reach. One way is left, in the window alone: a page that plays sound can name a picture for the desktop's media
controls, and a desktop may fetch it. On macOS 14 and later every request a page loads goes to a proxy that is not there. WebRTC,
whose UDP no proxy carries, is switched off through WebKit's own (private) preference, read back:
where it does not stay off, the page does not run, and the panel shows its text with the reason. A
script also removes WebRTC from each page it loads into, a second layer only, since WebKit does not
run it in a frame's first empty document. DNS prefetching and link auditing are off where WebKit lets
them be switched. That is less than no network. The proxy functions are new in macOS 14 and are looked up at run time, so the app starts on 13;
`release-macos.sh` fails if one is linked. macOS 13 has no proxy setting: there the policy below
alone keeps other sites out, and the panel says so. Where the proxy cannot be set on 14 or later,
the app logs why and the panel says the network could not be shut off.

**Asked only where a page wants something.** A page that names nothing of another site has no line over it. One that
does says **Parts of this page come from other sites.**, with **Load them**. That is read from the page's own text
before it runs (`core/forge/artifacts/elsewhere.rs`): an https address of a script, a style, a font or a picture, which
the policy would let in. Links do not count, nor what stays shut either way (requests, frames, film and sound). What a
script puts together while it runs is missed, so the globe beside the page's name, **Load remote content**, does the
same for any page; pressed again it keeps other sites out. Both start the page again, a new program or a new view that
has the network, so what a page was allowed ends with it.

**The engine.** WPE WebKit or WebKitGTK on Linux, driven directly so its sandbox (bubblewrap) is on before any
page process starts, and WKWebView on macOS, with delegates of the app's own. Every permission (camera, microphone,
location, notifications) is refused, and so are new windows, downloads, a navigation away (a link,
a `file://` address), file pickers, the context menu and the developer tools. On Linux a window of its own goes through X, Xwayland on a
Wayland desktop: WebKitGTK on Wayland breaks on some drivers. A Wayland desktop without Xwayland
shows the text, with the reason.

**What the app says is true.** The panel says the page runs only once it shows: its first frame
drawn in the panel on Linux, or loaded in a window of its own, and its content committed on macOS, so a slow
picture never stops a page already there. When the
page's process ends or its window is closed, the panel says so, shows the text and offers **Show
the page** again. A page that has not shown within 15 s, or whose panel is closed first, is stopped.

The page is served from memory under its own scheme. Its policy (`core/forge/artifacts/page.rs`) is sent as a
header and as a `<meta>` placed after any doctype:

- **Allowed:** its own inline scripts, styles, `data:` and `blob:` pictures and fonts.
- **With the network:** scripts, styles, fonts and pictures over https too. Those sites see each
  request, and a page can put what it shows into one. A resource hint (`preconnect`) still opens a
  connection to any address, sending nothing on it: the policy does not cover hints.
- **Always refused:** requests of its own (`fetch`, XHR, sockets), frames, forms, `<base>`.

`scripts/page-check.sh`, a step of the check wherever Xvfb is, runs a hostile page in the Linux program
(`crates/page/check/hostile.html`) under a policy that lets everything through: cut off, none of its
ways out (WebRTC's UDP included) reaches a listener on the machine, no service that looks names up is asked, and its
processes see only the loopback; with the network, as a control, they do reach it, also in a made-up home. A page that takes memory in a loop without an end,
or processes that forked away from it, are ended with the limit set low, and a page in a loop goes with the app. It starts the program from a thread that ends once the page
shows, as the app does, and fails if the page does not outlive it.

A page kept in a comment (Bitbucket, GitLab) is read from the cache where this machine put it up,
else from the pull request's attachments through the artifact adapter, else from the repository's Downloads with the token, else through the artifact adapter by its address, and runs the
same way on Linux and macOS. One over 8 MB, or one the adapter does not serve, shows its text with
the reason. Where the page cannot start, the panel says
why and shows the text, with everything that runs taken out (`artifacts::reading`). Elements side by side are
read apart, and a table with no rows, which a script fills, is left out. The text is
read once, when the artifacts arrive or with the page where the comment only names it, never while drawing.
Where the page itself cannot be read there is no text either, and the panel says why. Where the person has not
allowed the artifact adapter to reach it, the panel says so in amber with **Allow**, and shows the page once that is
pressed in the browser. **Open in browser** opens the page's address in
the system's browser, or where it has none a copy with the same policy written into it.

A Markdown artifact is drawn the way a description is. Of a file kept here with a text over 512 KB or 2000
blocks the first part is drawn, and the last line says that it goes on.

### Inside the window on Linux

`murdock-page-inline` (`crates/page-inline`) draws the page off screen with the system's WPE WebKit, and the
app draws the pixels in the panel and sends back the mouse, the wheel, the keys and what an input method
writes. `crates/page-lines` is what the two say to each other.

**The library is the system's.** The program links nothing of it and looks for it when it starts, so it
starts without.

**A window of its own is for an engine that never worked, and a page cannot choose it.** The program first draws
an empty page the whole way, through the processor or the card and into the shared memory, and only then says it
is ready and loads the person's page. Whatever goes wrong before that word (no WPE WebKit, one older than 2.54
or laid out another way, a crash, 15 s without it) happens with nothing of the page loaded, so the page gets a
window of its own and the panel says why. Whatever goes wrong after it may be the page's doing, so the panel
says why and shows the text.

| System | Package | 2.54 or later | For a window of its own |
|---|---|---|---|
| Arch and its kin | `wpewebkit` | yes | `webkit2gtk-4.1` |
| Debian | `libwpewebkit-2.0-1` | testing and unstable; 13 has 2.48, too old | `libwebkit2gtk-4.1-0` |
| Ubuntu | `libwpewebkit-*` | no: the last is 2.36, in 22.04 | `libwebkit2gtk-4.1-0` |
| Fedora | none of Fedora's own | no: it was dropped; a COPR builds it | `webkit2gtk4.1` |

**Settings › Artifacts** and `murdock artifact setup` say how pages open on this system and why, with the one
command that would open them in a better way (`app/artifact_page/setup.rs`), and of each package what it is, why
the app needs it and a link to its home. It is never run for the person, and
only the panel leads there: somebody who opens no page never hears of it, from `install.sh` neither. The answer is the page
programs' own: an empty page is drawn all the way, and `murdock-page --try` goes into its sandbox and opens no
window. On Debian, Ubuntu and their kin apt says which version there is to install. Ubuntu 24.04 lets no program
make a sandbox until an AppArmor profile allows it: no package mends that, so no command is given. Settings looks
when the place is opened and when the window comes back to the front. A page opened after an install is inside the
app, with no restart.

**Nothing the program says is believed.** The app makes one block of memory for the frames, 8192 by 4320
pixels, and seals its size, so the program cannot cut it short while the app reads. A frame names its size and
the part that changed. The app reads it only when all of it lies in the memory, it came in its turn (one frame,
then the app's answer, then the next), a picture of a new size is whole, and it is no bigger than the app ever
asked for in this run. Frames of the size before are on their way while a window is resized, so one that is
smaller than the last asked is no lie. A line has a longest length, words besides frames have a rate in number
and in bytes, and the first thing that is wrong stops the page and says why
(`oracle_page_frames`). Text a page copies reaches the clipboard only within a second of the person's own
press or key in the page, whatever they pressed, as a browser has it.

**What the page can reach.** One more bubblewrap goes around WebKit's own: `/usr`, and the fonts and
certificates of `/etc`, all to read; no home, no runtime folder, no display, nothing of `/sys`, none of the app's
open files, and no network until it is asked for, which also brings the name lookup files of `/etc`. Even
then the web process, where the page's scripts run, keeps a network of its own with nothing in it; WebKit's
network process alone is outside it. It writes to the frame memory and to folders in memory. `/tmp` and `/dev/shm`
are 64 MB each for the program and WebKit's network process. WebKit gives its web process two of its own in their
place, as big as the system makes them (half the machine's memory each), and what is in those is not counted below.
WebRTC is off. The walls need bubblewrap 0.7 or later.

**Neither program is started with the app's environment**, which can hold tokens (`page_command`). The one for the
panel gets `PATH` and `LANG`, bubblewrap too, and has a process list of its own, so it cannot see the app to read
it from there. The window of its own lives in the person's session: it gets the names its screen, looks, fonts,
sound and input method go by, and the session's processes and files are in its reach. There WebKit's sandbox around
the page's scripts is the wall. With the network, code that got out of WebKit's sandbox in the window of its own could
read the app's environment, tokens too, as it could before; cut off, the kernel refuses that. With the network both get `http_proxy` and its kin; the panel's page knows a proxy
only from these, not from the desktop's settings.

**A part of each program waits outside and ends the page** (`run_watched` in `crates/page-lines`), with every
process that came from it:

- *When the app is gone*: its side of the pipes is closed. This also holds when all that is inside hangs.
- *When the page's processes have more than 3 GB together.* A process that forked away counts too, and memory
  that processes share counts once. It looks four times a second, more often the nearer the page is to the limit,
  up to a hundred times, and for new processes once a second far from it and ten times near it. With the limit set to
  900 MB a loop that only takes memory was ended within 0.6 s and 100 MB past it; eight workers at once, within
  0.4 s and 450 MB past. Looking costs 0.01 of a core while a page is open and up to 0.07 near the limit.
- *When it started more than 500 processes.* A page has about ten.

It signals no process by its number, which the system gives to another program once the process has ended. Each look
finds the processes below it anew, opens each one's folder in `/proc`, asks through that whether it is below, and
sends the signal through it too: an opened folder stays that one process's, and is nobody's once it has ended.

The limit is a best effort, with the kernel behind it. A page that fills memory on many threads can be gigabytes past
it before the next look, and memory no process has mapped and the graphics card's are not seen. When the machine runs
out, the kernel ends the page's processes before any other. WebKit itself ends the process of a page in the panel at
2 GB, looked at every 2 s and only between two things the page does. A heavy page at 2 pixels per point that scrolls
and is resized peaked at 0.76 GB.

**The graphics card or the processor.** The page is drawn on the graphics card, which takes a fraction of the
processor while a page scrolls, above all at 2 pixels per point. With `[ui] pages_on_graphics_card = false`
(Settings › Artifacts) it is drawn on the processor. There OpenGL gets six threads at most:
one for each the machine has cost much more for the same picture. The card puts its render node
(`/dev/dri/renderD…`) inside the sandbox with what `/sys` says of that card, and with NVIDIA's own driver also
`/dev/nvidiactl` and the card's `/dev/nvidia…`: code that breaks out of WebKit's web process could then talk to
the graphics driver, and a broken driver call can hang the desktop. Drawn on the processor, none of these is
inside. The window of its own gives a page all of the
card's nodes, the one that drives the screen too, as WebKitGTK does for any app.

A page that crashes or hangs with the card, or whose program says the card does not draw, is started once more on
the processor by itself, from its beginning. This holds before the page is loaded (the empty page shows whether the
card draws) and while it runs. Every later page is then drawn on the processor until the app closes; the setting
stays as it is. A page that took more memory or processes than it may is not started again. One that hangs after its
first picture is noticed when the card does not finish a frame or the program stops reading what it is told. The log
says which of the two drew a page, and why.

**What it costs.** At 2 pixels per point, scrolling takes 1.4 to 2.8 cores on the processor, by what the page is,
and about 0.2 with the card. Anything that moves by itself costs while it shows: a small spinner takes 0.36 of a core
on a 60 Hz screen and 0.86 on a 144 Hz one, or 0.06 with the card.

**At rest it draws nothing.** The program draws its next frame only when the one before is on its way to the
screen, so the window sets the pace; a page that stands still, or is hidden, draws nothing. The log has each
page's frames, bytes and time from an input to its frame when it closes (`artifact page`, at info).

`scripts/page-inline-check.py`, a step of the check, plays the app with no display: the hostile page above on
the processor and, with `--card`, on the graphics card, what each of its processes can see, bubblewrap's own
included, a card that fails, an app that is gone while the program hangs, a page that takes memory in a loop
without an end, a tree of processes that takes too much, a proxy, a library that ends the program, and a machine
without WPE WebKit. Where the library is not installed only the tree, the ending library and the missing one run,
with a stand-in for it; a debug build takes a `usr` folder that has it in `PAGE_INLINE_TEST_USR`.
`scripts/page-modal-check.py`, the step before it, opens a page in the app's own panel with a program that fails
in each way there is, and looks for the picture, the window or the reason. It needs no WPE WebKit, and tries the
real program too where there is one.

Not done: a page's own pointer picture shows as an arrow, a press of Shift, Ctrl or Alt alone does not
reach the page, and nothing is dragged into or out of it.

## On the phone

A change lists its artifacts above its files: name, who wrote it, its commit, and whether it is possibly out of
date. A Markdown one reads like a description, with its pictures and charts. An HTML one shows in the app's web
view (`ui/WebPage.tsx`), which is in Expo Go. The computer reads the page and puts its policy in it
(`page::for_a_plain_view`); the phone never asks for the page itself.

- **Scripts never run.** With them on, `hostile.html` sent packets by WebRTC, which no policy stops and the web view
  has no switch for, and its `alert` and `prompt` looked like the app's own. A page that has scripts says they are off.
- **Nothing loads from other sites until asked.** The policy is as on the computer. It says nothing of a `<link>` that
  only opens a connection, so cut off a page has no `<link>` at all. A page that names a style, a font
  or a picture of another site says so, and **Load them** lets these come over https, for that page as it is now:
  written anew it asks again. Any other has no such line, and as no script runs, none asks for more.
- **It goes nowhere.** A tap on a link to another place does nothing, and new windows are refused. It has no
  storage, no address, and nothing of the app's.

On 2026-12-19 an iPhone simulator drew `hostile.html` without the one host name in it, and no request came to
listeners beside it. With its policy taken out and scripts on, they did. This has not run on a real iPhone, and no
check runs it. On Android the web view lets a page go on when the app is slow to answer, so the text shows instead.

## Not done

- Version history is read as the newest version only. `GET …/artifacts/{name}` has the rest.
- The phone shows an `.html` file kept here only as **Open in another app**; an `.md` one it reads.
- The phone runs no scripts of a page, has no way to add or remove an artifact, and shows a page's text on Android.
- The picture on a tile has not been made on a Mac yet.
- The page inside the panel on macOS has not run on a Mac yet, and no check runs `hostile.html` there.
