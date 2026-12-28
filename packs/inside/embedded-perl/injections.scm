; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
((code_tag (tag_content) @injection.content)
 (#set! injection.language "perl"))

((expression_tag (tag_content) @injection.content)
 (#set! injection.language "perl"))

((raw_expression_tag (tag_content) @injection.content)
 (#set! injection.language "perl"))

((line_code (line_content) @injection.content)
 (#set! injection.language "perl"))

((line_expression (line_content) @injection.content)
 (#set! injection.language "perl"))

((line_raw_expression (line_content) @injection.content)
 (#set! injection.language "perl"))

((non_directive_text) @injection.content
 (#set! injection.language "html")
 (#set! injection.combined))
