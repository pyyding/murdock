; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
; TeX/LaTeX in Substance/Style labels
((latex) @injection.content
 (#set! injection.language "latex"))

; String-based labels are often TeX as well
((label_stmt (string) @injection.content)
 (#set! injection.language "latex"))
