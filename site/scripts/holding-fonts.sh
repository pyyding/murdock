#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
fonts=src/assets/fonts
title=$(node --input-type=module -e 'import { site } from "./site.config.ts"; console.log(site.name, site.tagline)')
subset() {
  uvx --from 'fonttools[woff]' pyftsubset "$1" --text="$2" --flavor=woff2 --output-file="$fonts/holding-$3.woff2"
}
subset "$fonts/arimo.woff2" 'Read the docs →GitHub ↗' button
subset "$fonts/arimo.woff2" 'Read the docs →Download for Mac Linux ↓Also or (x86-64)' download
subset node_modules/@fontsource-variable/space-grotesk/files/space-grotesk-latin-wght-normal.woff2 "${title}abcdefghijklmnopqrstuvwxyz" title
# The share image renderer needs a full TrueType face for arbitrary page titles.
uv run --no-project --with 'fonttools[woff]' python - <<'PY'
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
font = TTFont('node_modules/@fontsource-variable/space-grotesk/files/space-grotesk-latin-wght-normal.woff2')
font.flavor = None
instantiateVariableFont(font, {'wght': 700}, inplace=True, updateFontNames=True)
for record in font['name'].names:
    if record.nameID == 1: record.string = 'Space Grotesk'.encode(record.getEncoding())
font.save('src/assets/fonts/space-grotesk-bold.ttf')
PY
