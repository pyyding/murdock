; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
((evaluation_block (prompt_line (expression) @injection.content))
 (#set! injection.language "elixir")
 (#set! injection.combined))

((result) @injection.content
 (#set! injection.language "elixir"))
