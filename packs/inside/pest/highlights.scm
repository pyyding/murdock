; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
(line_comment) @comment
(block_comment) @comment

[
  "("
  ")"
  "["
  "]"
  "{"
  "}"
] @punctuation.bracket

((identifier) @variable)
((builtin) @type.builtin)
((const) @constant)

[
  (string)
  (character)
] @string

[
  "_"
  "@"
  "$"
]@keyword.storage.modifier

[
  "~"
  "|"
  "="
  "+"
  "*"
  "&"
  "^"
  "!"
  "?"
  ".."
] @operator

[
  "ANY"
  "DROP"
  "EOI"
  "NEWLINE"
  "PEEK"
  "PEEK_ALL"
  "POP"
  "POP_ALL"
  "PUSH"
  "SOI"
] @keyword
