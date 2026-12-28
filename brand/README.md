# Murdock brand assets

Logos and icons for showing Murdock on a site, in a README or in an integration.
Each is in `svg/` and `png/` under the same name; `favicon/` holds the browser and touch icons.
The app's own icons are in `crates/desktop/assets/`. `scripts/icons.py` draws every copy of them and the
dog from those, and `drawn.json` says which drawing each picture is of.

| File | What it is | Use it for |
|---|---|---|
| [`icon`](svg/icon.svg) | App icon | Launchers, stores and avatars |
| [`icon-red`](svg/icon-red.svg) | App icon, red | Stickers and social |
| [`dog`](svg/dog.svg) | Dog | No background. Light backgrounds |
| [`mark`](svg/mark.svg) | Mark | Takes the colour of the text around it, at any size |
| [`mark-auto`](svg/mark-auto.svg) | Mark, automatic | Black in light mode, white in dark. READMEs and project icons |
| [`logo-black`](svg/logo-black.svg) | Logo, black | Light backgrounds |
| [`logo-white`](svg/logo-white.svg) | Logo, white | Dark backgrounds |

`mark` uses `currentColor`: pasted into HTML, it takes the colour of the text around it. Below
32 px use the mark, not the full-colour dog.

Colours: white `#FCFCFC` (the dog and the mark on dark), the icon's and the dog's black `#0D0D0F` and eye red `#FF3B1F`, and ink `#121412` for the mark. Paper, for a page and never for the dog: `#F3F1EC`.

Leave clear space of about one ear's height, don't stretch, rotate or redraw the dog, and use the
logo to point to Murdock, not as the logo of another product.
