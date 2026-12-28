; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
(comment) @comment

(requirement (package) @variable)
(extras (package) @variable.parameter)

; "==" | ">" | "<" | ">=" | "<="
(version_cmp) @operator

(version) @constant.numeric

(marker_var) @attribute

(marker_op) @keyword.operator

[
  "[" "]"
  "(" ")"
] @punctuation.bracket

[
  ","
  ";"
  "@"
] @punctuation.delimiter

[
  "${" "}"
] @punctuation.special

"=" @operator

(path) @string.special.path
(url) @string.special.url

(option) @function

(env_var) @constant

(quoted_string) @string

(linebreak) @constant.character.escape
