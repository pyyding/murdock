; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
(comment) @comment

; The node name on the left of `=` being defined.
(definition) @type

; References to other rules.
(identifier) @variable

(label_name) @label

(token) @string

[
  "="
  "|"
  "?"
  "*"
] @operator

":" @punctuation.delimiter

[
  "("
  ")"
] @punctuation.bracket
