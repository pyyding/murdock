# Pictures and files of a change

Files kept with a change (`murdock asset add`): pictures in the description, "Assets · N" in the side
column, and a viewer with arrows and "N / M" that a `#asset=N` link opens.

## Sub-features

- `description`: pictures added with `--describe` show in the description, in order.
- `side`: "Assets · N · local · in the description".
- `viewer`: `#asset=N` opens the viewer at N; the arrows step; Escape closes it.
- `recording`: a press plays it in the description or large; the keys of "Watching a recording" in the sheet.
- `order`: the viewer's N is `murdock asset list`'s N.

## How to get to it (user POV)

- A click on a picture in the description; a `murdock://diff/PATH#asset=N` link.

## Driving it with vm

Preconditions: baseline (docs-world adds before.png then after.png to web-console's keyboard-filter);
`$V up`; `C=$($V where | sed -n 's/^worlds //p')/world/code`.

| Action | Command | Observe |
|---|---|---|
| The list | `$V cli assets-5-list --in web-console -- asset list` | 1 before.png, 2 after.png |
| Description | `$V open "murdock://diff$C/web-console#overview"; $V shot assets-2-overview` | before ("Click to filter", six names) then after ("bo": Borealis, Cobalt); Assets · 2 |
| Asset 1 | `$V open "murdock://diff$C/web-console#asset=1"; $V shot assets-1-asset1; $V key Escape` | before.png ("Click to filter", six names), 1 / 2 |
| Asset 2 | `$V open "murdock://diff$C/web-console#asset=2"; $V shot assets-3-asset2; $V key Escape` | after.png ("bo"), 2 / 2 |
| Asset 0 | `$V open "murdock://diff$C/web-console#asset=0"; $V shot assets-4-asset0` | a toast: no asset 0, `asset list` numbers from 1 |
| A page | `$V cli page --in web-console -- asset add FILE.html`; `$V cli r --in web-console -- refresh`, open `#asset=3` | it runs in the panel at once, "The page runs with other sites kept out." over it; an `.md` file reads as text |
| A recording | `ffmpeg -f lavfi -i testsrc2=s=1440x900:r=15:d=12 -pix_fmt yuv420p FILE.mp4`; `$V cli rec --in billing-api -- asset add FILE.mp4 --caption C`, then `pr 1 description edit --file D.md` with `![C](asset:4)` in it (docs-world files three there); `$V cli r --in billing-api -- refresh`, open `#overview`, click it | it plays in place with a bar; space, left, right, Home, s and f work; Escape puts the still back and stays on the page; scrolled away it pauses; with a sound track the button reads "Play with sound"; no `ffmpeg` child is left |
| A GIF | `ffmpeg -t 6 -f lavfi -i testsrc2=s=960x540:r=15 FILE.gif`; `$V cli gif -- pr 1 comment add '![C](file:///…/FILE.gif)'`, open `#overview` | it plays by itself in the comment; with `$V key ctrl+k` over it, it stands |

## Gotchas

- Put a stand-in `xdg-open` first on PATH before a recording that cannot be read: it goes to the system's player.
- `asset list` says "not used" for pictures waiting for the description of a branch not on the host yet.
