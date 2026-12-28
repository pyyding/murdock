; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
(comment) @comment.line

(identifier) @variable

(boolean) @constant.builtin.boolean
(number) @constant.numeric.integer
[
  (unquoted_string)
  (quoted_string)
] @string

[
  "\\"
] @punctuation.delimiter

[
  "="
  "+="
] @operator
