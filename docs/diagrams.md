# Diagrams

A fence of Mermaid in a description or a comment is drawn as a diagram: flowcharts, state charts and
sequence charts. The code is `crates/core/src/diagram/` (reading and layout), `crates/core/src/forge/charts.rs`
(the host) and `crates/host-text` (finding a fence, as `pulldown-cmark` reads plain CommonMark). How a diagram looks is decided once, in `diagram/paint.rs`;
`crates/desktop/src/diagram.rs` puts its marks on the page and `diagram/picture.rs` in a picture.
Nothing in a diagram runs or is fetched: a click, a link or a script in one is dropped.

## On the page

- One that cannot be read is shown as its text, with "Not drawn" and why. Where its picture was attached,
  that picture stands there instead.
- One that takes too much work to lay out is the line "A diagram too large to draw", with its text behind a press.
  The work is counted in steps (`MOST_STEPS`), never in time, so a diagram is drawn on every computer or on none.
- One a little too wide is made smaller, never under the size of code. A wider one scrolls sideways and
  opens where it begins. One far taller than 800 is cut there. A click opens the whole diagram.
- In a comment and on the phone it is a picture made from the same layout (`diagram/kept.rs`), one for light
  and one for dark.
- Every mark that has a meaning has a sign beside its colour.

## On a host that draws none

GitHub and GitLab draw Mermaid themselves, so the text goes there as it is. Bitbucket shows it as code, so
**a diagram's text never goes there**. `ProviderKind::draws_charts` says which a host is, and `forge::cache::Cached` is
the one place where a text changes on its way out and on its way back. Everything else in the app has the text
as it was written. Behind that, the Bitbucket client takes words only as a `HostText` (`crates/host-text`), which
nothing makes but taking the diagrams out, so a road that forgets does not compile.
Only text that Murdock itself sends to the host's API counts: a commit's message is its author's, and a push takes it
as it is.

| | |
|---|---|
| On Bitbucket | a picture among the pull request's attachments, and one plain line where the diagram stood: ``Diagram: `How-undo-works.diagram-<hash>.png` (in Attachments)`` |
| In Murdock | the diagram, in the place of that line. Never both |

- The file is a PNG that holds the diagram's text, so any Murdock reads it back and draws it. Its name is the
  heading above it, `.diagram-` and a hash of its contents, and other bytes under that name are refused. An
  artifact's file never has such a name.
- One Murdock cannot draw goes up as a text file, `NAME.diagram-hash.mmd`.
- In a merge's message and in a title a diagram is left out, with nothing in its place, and so is a heading that
  had nothing else under it. The message Murdock proposes has none on any host.
- It goes through the connection's artifact adapter, which needs `attach` and `attachment`
  (`docs/artifact-adapters.md`). Downloads is not used.
- **When it cannot go up**, the text is saved all the same, the line says `(could not be attached)`, and the app
  still shows the diagram, with "Only on this computer" and why. The next save of that text tries again.
- A diagram written here stays in `charts/` in the app's data folder. Nothing takes it away, not even its upload.
- One over 50,000 letters never goes up: it stays on this computer, that is said, and the rest is saved.
- **When its file is gone from the host**, the page says "No longer attached", and the next save puts it up again.
  The host is asked each time the page is read.
- **When it cannot be read**, the page has one line that says so and why. So the same text can read one way on a
  computer that has fetched the file and another on one that has not.
- The plan of `push` says what becomes of each diagram, in its place, and shows none of its text.
- Saving a text again attaches nothing that is there already.
- A changed or removed diagram's old file is taken off once no text of the pull request names it, and only
  where the host says this account put it up. One that went up for a text the host then refused stays for the next try.

Laws: `core/tests/oracle_forge_charts.rs`. Try it: `MURDOCK_FAKE_PICTURES=attachments` makes the
made-up Bitbucket one that keeps attachments.
