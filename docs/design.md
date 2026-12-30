# The system under the look

Where the values live, and the floor. It does not say what the app should look like: that is open.

## Where values live

| What | Where |
|---|---|
| Built-in themes | `crates/desktop/themes/<id>.json`, listed in `crates/desktop/src/theme.rs`. Nothing else in the crate spells a colour |
| Colours worked out from the theme's own | `theme/list_pane.rs`: the list's ground, its lines, the rows under the pointer and open, and the inks on them. `ui::person_ink`: a person without a picture |
| A reader's own theme | The same file in `~/.config/murdock/themes/` (`skills/murdock-theme`) |
| Text roles and sizes | `crates/desktop/src/typo.rs` |
| Spacing | gpui's 4 px steps (`gap_2()`) |
| Controls | `crates/desktop/src/ui.rs`; how they are pressed, and Tab's ring: `kit/src/control.rs` |
| Fields to write in | `crates/desktop/src/field.rs`; their keys, the list and the menu under them, their label: `kit/src/field.rs` |
| Dots, pills, banners, an empty page | `ui.rs` and `settings/widgets.rs` give them their colours; their shape: `kit/src/mark.rs` |
| Dialogs | `ui.rs` (`dialog`, `modal`); how they come and go, and who has the keyboard: `kit/src/dialog.rs` |
| Menus | `menu.rs`; how they behave, and where a menu or a card hangs: `kit/src/menu.rs`, `kit/src/popup.rs` |
| What is raised | `ui::raised`, its ground. A card that a press closes: `ui::popover`. One that comes with the pointer: `kit/src/hover.rs`. A tooltip: `ui::Tips` |
| Lists: the keys, the marked row and how far it scrolls | `kit/src/list.rs` |
| Toasts | What they say and do: `app/toasts.rs`. How long they stay, where they stand and how they move: `kit/src/toast.rs` |
| What lies over what | `layer.rs` |
| Boxes that scroll, each with its bar, and the bar | `kit/src/scroll.rs`, `kit/src/scroll/bar.rs`. `scroll.rs` has its colours, and the wheel over a page with editors in it |
| Selecting text, and what a drag is | `crates/desktop/kit`, whose rules are tested there. `select.rs` names the app's columns |
| Putting things in order by dragging or with the keys | `crates/desktop/kit/src/order.rs`: the others move aside live, and whoever draws them hears one move. `Picks` says whether a press picks the one under it (file tabs) or only a click |
| Pictures and files picked up and dropped | `crates/desktop/kit/src/drop.rs`. `app/pasted.rs` says where they may be dropped |
| Buttons that show on hover | `reveal.rs` |
| Icons | `icon.rs` |

A theme is a pair of palettes: one for the app and one for code. Code is drawn on `t.code()`, everything
else on `t`. A button or a pill reads the palette itself, so one that stands in code says `.on_code()`.
The roles have the names of Zed's theme schema.

To change the system, change these files. They are not fixed.

Sizes: every text size is a `FONT_*` role and every space a step of the 4 px grid. A value that is
geometry says so where it is written.

## Layout

Normative for the pull request page and the window's top strip (2026-12-17), and for the list (2026-12-19).

- **Edges.** Things line up on a few shared edges: the page's crumb, title, status and description on the
  page's left edge; the side column on its own left edge, with every trailing control on its right edge.
  Every row of the side column is a `detail::side::Line`: a mark slot one small icon wide, whatever the
  mark (an icon, a dot, a spinner), the words from the next edge, lines under them from that same edge,
  and its controls flush right. A row with no mark starts its words on the column's edge. Leaving an edge
  says nesting and nothing else: one step is `detail::side::INDENT` (a mark and its gap, 20 px). Measured
  as gpui lays it out in `detail::side::measure`.
- **A repository's page** (2026-12-23) stands on the same edges: the code page's file tree where a file has it too, so
  nothing moves as one opens, the README in the description's column, and the pull requests and tags as side rows, 264 wide,
  a title on two lines at most. Where there is no room for those beside the README they go under it, the branches under
  the line of trunk. The tree starts right under the strip, on the page's ground in both, and its names fade in there. "Find a file" stands in
  the strip. Deep folders indent less in a narrow tree, so 112 stay for a name.
- **Space, not lines.** Sections, the page's head and its body, and groups of the side column are parted by
  space. A line is drawn only through `crate::rule`, for one of its closed list of reasons (`rule::Parts`):
  a bar over its content, two panes side by side, items inside one card, the author's
  `---` or quote, the stack's spine, a dotted "opens on hover", the chosen tab, where a drag lands, a drag
  handle, a mark or meter. The design ratchet refuses every one-sided border, and any thin fill, in the
  files of the pull request's page (`PAGE` in `scripts/design-ratchet.sh`): `crate::rule` draws them.
- **Spacing steps.** 4 inside a row (between its lines), 8 between controls, from a heading to its rows, 24 between sections (`detail::SECTION_GAP`) and under the page's head, 48 between
  the page's column and its side column.
- **Type.** The page title is the page step (22), semibold, once per page. Prose 15, body 13, the side column 12,
  facts, ages and section headings 11. Weights: normal;
  medium for headings, a list row's title and the row in front; semibold for the page title and for the
  checked-out branch in the list.
- **The description's column.** One width for every block of a description, text, table, code and
  picture alike: `page::PROSE_W` (800), or the room where the window leaves less (`page::stand`).
  It reads the window alone, so no pull request moves what stands beside it.
  A table shares that width among its columns from the text's real widths (`tables::share`): every cell
  on one line if that fits, else sentences wrap, else every word whole, else long words broken, and only
  a table that still does not fit scrolls inside itself. A heading keeps to three lines until the table
  scrolls, and a wrapped cell keeps to its column's edge, each row ending with its last letter
  (`select::broken`). A table narrower than the column keeps its own width. Its text is body 13 in the
  text colour, on lines of 20. Code never wraps: a long line scrolls inside its block.
  What scrolls sideways fades at the edge that hides more, into the ground it stands on, hovered or not
  (`scroll::Area::fading`, `scroll::Ground`), and has a bar only under the pointer (`scroll::bar_across`).
  The page's own bar stands beside the column, past its right edge. `<br>` breaks the line in a cell
  and in a paragraph on every host; an editor shows it as it was written.
- **A click** that opens an editor was pressed and let go on the same text with nothing dragged
  (`murdock_kit::text`). A cell is sent to the host only when its text changed. An open cell is a bare
  field that wraps as its text did, with its ring laid over it and never lower than the cell was:
  nothing on the page moves. A source longer than what it draws (a link) may add a line.
- **A drag that selects** goes over every text of one column (`select::column`) and over nothing else.
  The pointer between two texts takes the nearest one of that column. Held at the edge of the box that
  scrolls up and down, it scrolls on until the column's text ends. A text drawn with `select::prose` or
  `murdock_kit::text::grab` is in; a page that draws text any other way leaves a hole in the drag.
- **Why a dialog's button is off** goes to `Dialog::why`: a slot beside the button that keeps its two lines when
  empty, so the buttons stay where they are when the reason comes or goes. Keep a reason to two lines.
- **Text that is read** is `select::read`, wherever it stands: a note, an error, a fact, a path. It is one
  column with what is drawn round it (`select::page`), in the order it is drawn, so a card names its column once
  and its texts need no places. `Dialog`, `popover` and the settings' notes do it themselves.
- **A label is not text**: a heading of a section, a field's or a setting's name, a count, a state's word, what an
  empty page says. It is `select::label`, and a drag, the keys and copy pass over it. In doubt: would a person ever
  paste it? Words given to `meta`, `titled` and `pill` are labels: an error, a path or a
  branch goes in as `select::read`, and in a pill with `.read()`.
- **What is pressed as a whole** (a button, a tab, a row) has plain words, and `select::keep_off` where it stands
  in such a column. A text in it that a person copies too, as a file's path, is `select::read`: a press is still
  the row's and a drag selects. `.pressed()` on it keeps the row's pointer.
- **Colour** only where it says a state: a state's dot, icon and word, a failing build, changes requested.
  Everything else is text, muted or faint; links are the accent. A ticket's key in a title is the
  exception: it has the title's colour everywhere, and is underlined under the pointer (`select::in_title`).
- **The page's head**, read or with its code: the crumb (repository / number, branches, author, size),
  the title, then where it stands. Loading draws the same slots, on both pages, and a rule under a
  fact takes no room, so a read that lands moves neither the title nor the text.
- **A pull request being read** (`detail/early.rs`) is drawn by the page's own code from what the list has: its text, its
  reviewers, its stack. Rules and builds have the lines they took on the page read last in that repository.
- **The pull request's page** stands by the window's width and the artifacts panel alone (`page::stand`, with its
  laws), so nothing it reads moves it. The text is `page::PROSE_W` wide, with the threads under it. The list of who
  reviews it, what holds it up and what changed is right of the text from `page::ROOMY` on, else under the text, in
  two halves where they fit; its groups come from `side::side_groups` in one order, and an empty one is left out.
  The code has a page of its own, behind **Code** in the strip.
- **The artifacts panel** is right of all that: every picture, recording, page and file of the pull request as a small
  one in a row, and the chosen one large. It is opened and closed, dragged and remembered, and never leaves the page
  less than it needs. Closed, its row stands under the page's head, and in the text a picture is one line that opens it. An
  artifact that comes while somebody reads is counted in the strip and moves nothing until the panel is opened. In a window
  narrower than `ROOMY` there is no panel: an artifact fills the window, and Escape goes back.
- **A long description** is cut between two of its blocks, and the link under it names what is left
  (`detail::read::cut`).
- **One ground.** The strip, the list, a pull request and History stand on the page's ground, with no pane and no
  line between them. Only the code has its own.
- **The top strip** starts with Back, on every page but the list, and the repositories' menu, cut at `home::PICKER_W`.
  Over a page that is two buttons: the name goes to its list, the caret opens the menu. Over a commit the strip is a path
  and nothing else (`app/path.rs`): the pull request's title is cut first, down to its number, then the repository's
  name. The page's own follow: whom it asks, its title once that has left the screen (the number alone in a narrow window), its buttons. The window's close
  ends it, parted by air. Where it gets tight the repository's name gives way first, down to its
  picture. On a Mac the strip leaves the traffic lights their room (`theme::TRAFFIC_W`, `home::trigger_left`) and
  nothing is drawn under them.
- **The row of repositories** stands in the strip over the list alone, from the list's left edge (`app/repo_row.rs`).
  It and the repositories' menu show one order. Only the person's own hand moves a name: a drag, a connection, the
  window's width, hiding one. Choosing one never does.
- **Several repositories** are lit in the row, ticked in the menu and named in the selector as "2 repositories", with
  their names in its tooltip. The three always say the same (`app/place.rs`). "+N" is lit when it hides a chosen one.
- **The list** is one column in the middle of the window, `home::HOME_W` wide, or the window less
  `home::HOME_SIDE` at each side; History has the same. Its tabs and its rows share one left and one right edge,
  `home::PANE_PAD`. The search opens in its own place among the tabs, and its close stands where its icon was.
  What is empty or not found is one block in the middle, at one height.
- **Settings and History** stand in the bottom left corner, one over the other, where nothing is written there
  (`Main::corner_free`). Over the code there is no gear, and History's icon is in the strip. It stays a clock: the arc
  of running work and the dot sit on its shoulder. Over a commit there is neither, also while work runs.
  **A new version** is on top of the two, in one box whatever its step, so nothing moves as it comes, loads or goes. Its words are its tooltip. The ring fills by what has really come: where
  no size is known, as in a build from a checkout, it stays gray (`ring.rs`).
- **An answer's toast** is a few words with nothing to press, as wide as they are, in the bottom right corner.
- **A list row** is one line in a 38 px slot (`theme::BRANCH_ROW_H`, `app/row.rs`): the repository's picture and name,
  the author's face and the word that says whose move it is, the title; then at the end the comments, who is asked to
  review it and its age. What it starts with has its own columns, so every title starts in one place, and a row with
  no author has a glyph there. A stack has its icon before what it says: counts in the text's ink, green with a tick
  once all are approved, a red bang where changes are asked for. A count that gains a digit moves nothing. What it ends with has none: each thing stands one gap from the next, against the right edge, and the title
  has the rest. In a narrow list the repository is its picture. Rows are parted by space, never by a line, and a
  group's heading by more of it.
- **Reviewers** are 16 px faces on top of each other, the first one over the rest, at most three and then "+N". A
  tick is on who approved, a mark on who asks for changes, and nothing on who is still asked. A row nobody is asked
  about has no place for them.
- **Which row** is told by its rounded fill alone: one for the row under the pointer, a much stronger one for
  the open row, and no bar beside either. A ring is the keyboard's, on the row a key put it on. Every built-in
  theme is held to it, and to the floor on those fills, in `theme/list_pane.rs`.

## The lints

`scripts/design-ratchet.sh` runs in `check.sh`. It stops a size, space, colour, layer or menu written by
hand where the system has one, and its message names the marker for a real exception.

## The floor

- Text holds 4.5:1 on every surface it is drawn on, a placeholder and a comment in code 3:1.
  `theme/floor.rs` holds every built-in theme to it, and lists what Paper and GitHub Dark still owe.
- No state is told by colour alone: a shape or a word says it too.
- Everything works from the keyboard, and where the keyboard is can be seen.
- Text that is read can be selected and copied.
- An icon with no word has a tooltip that names it.
- Figures that change or stand in columns are tabular.
- A button keeps its box when its words, number, icon or state change: it has room for the widest it can show,
  and what it says stands in the middle. A comment too, from Send on.
- What loads, is empty or failed says which of the three it is. A failure shows the host's or git's words
  and a way on. Nothing flashes for a quick read (`ui::held_back`).
