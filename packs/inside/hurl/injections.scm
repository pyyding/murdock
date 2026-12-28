; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
((comment) @injection.content
 (#set! injection.language "comment"))

((json_value) @injection.content
  (#set! injection.language "json"))

((xml) @injection.content
  (#set! injection.language "xml"))

((multiline_string
  (multiline_string_type) @injection.language
  (multiline_string_content) @injection.content)
  (#set! injection.include-children)
  (#set! injection.combined))
