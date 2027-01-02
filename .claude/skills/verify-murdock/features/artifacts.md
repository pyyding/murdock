# Pictures and files of a change

Files kept with a change (`murdock artifact add`): pictures in the description, "Artifacts · N" in the side
column, and a viewer with arrows and "N / M" that a `#artifact=N` link opens.

## Sub-features

- `description`: pictures added with `--describe` show in the description, in order.
- `side`: "Artifacts · N · local · in the description".
- `viewer`: `#artifact=N` opens the viewer at N; the arrows step; Escape closes it.
- `recording`: a press plays it in the description or large; the keys of "Watching a recording" in the sheet.
- `order`: the viewer's N is `murdock artifact list`'s N.

## How to get to it (user POV)

- A click on a picture in the description; a `murdock://diff/PATH#artifact=N` link.

## Driving it with vm

Preconditions: baseline (docs-world adds before.png then after.png to web-console's keyboard-filter);
`$V up`; `C=$($V where | sed -n 's/^worlds //p')/world/code`.

| Action | Command | Observe |
|---|---|---|
| The list | `$V cli artifacts-5-list --in web-console -- artifact list` | 1 before.png, 2 after.png |
| Description | `$V open "murdock://diff$C/web-console#overview"; $V shot artifacts-2-overview` | before ("Click to filter", six names) then after ("bo": Borealis, Cobalt); Artifacts · 2 |
| Artifact 1 | `$V open "murdock://diff$C/web-console#artifact=1"; $V shot artifacts-1-artifact1; $V key Escape` | before.png ("Click to filter", six names), 1 / 2 |
| Artifact 2 | `$V open "murdock://diff$C/web-console#artifact=2"; $V shot artifacts-3-artifact2; $V key Escape` | after.png ("bo"), 2 / 2 |
| Artifact 0 | `$V open "murdock://diff$C/web-console#artifact=0"; $V shot artifacts-4-artifact0` | a toast: no artifact 0, `artifact list` numbers from 1 |
| A page | `$V cli page --in web-console -- artifact add FILE.html`; `$V cli r --in web-console -- refresh`, open `#artifact=3` | it runs in the panel at once, with no line over it; one with `<img src="https://…">` has "Parts of this page come from other sites." and **Load them**; an `.md` file reads as text |
| A recording | `ffmpeg -f lavfi -i testsrc2=s=1440x900:r=15:d=12 -pix_fmt yuv420p FILE.mp4`; `$V cli rec --in billing-api -- artifact add FILE.mp4 --caption C`, then `pr 1 description edit --file D.md` with `![C](artifact:4)` in it (docs-world files three there); `$V cli r --in billing-api -- refresh`, open `#overview`, click it | it plays in place with a bar; space, left, right, Home, s and f work; Escape puts the still back and stays on the page; scrolled away it pauses; with a sound track the button reads "Play with sound"; no `ffmpeg` child is left |
| A GIF | `ffmpeg -t 6 -f lavfi -i testsrc2=s=960x540:r=15 FILE.gif`; `$V cli gif -- pr 1 comment add '![C](file:///…/FILE.gif)'`, open `#overview` | it plays by itself in the comment; with `$V key ctrl+k` over it, it stands |

## Gotchas

- Put a stand-in `xdg-open` first on PATH before a recording that cannot be read: it goes to the system's player.
- `artifact list` says "not used" for pictures waiting for the description of a branch not on the host yet.
