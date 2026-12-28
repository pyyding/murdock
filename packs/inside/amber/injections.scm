; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
; Inject bash into command content
((command_content) @injection.content
 (#set! injection.language "bash"))

; Inject markdown into documentation comments (///)
((comment) @injection.content
 (#match? @injection.content "^///")
 (#set! injection.language "markdown")
 (#set! injection.combined))

; Regular comments (excluding doc comments)
((comment) @injection.content
 (#not-match? @injection.content "^///")
 (#set! injection.language "comment"))
