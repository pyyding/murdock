; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
; Inject Haskell parser into bird-style code lines
((bird_line
  (haskell_code) @injection.content)
 (#set! injection.language "haskell"))

; Inject Haskell parser into LaTeX code blocks
((latex_code_line
  (haskell_code) @injection.content)
 (#set! injection.language "haskell"))

; Inject Haskell parser into Markdown code blocks
((markdown_code_line
  (haskell_code) @injection.content)
 (#set! injection.language "haskell"))
