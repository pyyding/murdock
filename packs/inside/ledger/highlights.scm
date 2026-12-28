; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
[
    (comment)
    (note)
] @comment

[
    (date)
    (interval)
    (quantity)
] @constant.numeric.integer

((account) @variable.other.member)
((commodity) @text.literal)

"include" @keyword.control.import

[
    "account"
    "alias"
    "assert"
    "check"
    "commodity"
    "def"
    "default"
    "end"
    "eval"
    "format"
    "nomarket"
    "note"
    "payee"
    "check"
    "A"
    "Y"
    "N"
    "D"
    "C"
    "P"
] @keyword
