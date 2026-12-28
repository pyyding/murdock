; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
((comment) @injection.content
 (#set! injection.language "comment"))

; https://github.com/cross-rs/cross/blob/main/docs/config_file.md
(pair
  (bare_key) @_key (#eq? @_key "pre-build")
  (array
    (string) @injection.content)
  (#set! injection.language "bash"))
