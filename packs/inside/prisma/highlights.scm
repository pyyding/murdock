; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
(string) @string

(enumeral) @constant
(number) @constant.numeric

(variable) @variable
(column_type) @type

(arguments) @variable.other.member
(model_declaration (identifier) @type)
(view_declaration (identifier) @type)

[
 "datasource"
 "enum"
 "generator"
 "model"
 "type"
 "view"
] @keyword

[
 (comment)
 (developer_comment)
] @comment

[
 (attribute)
 (block_attribute_declaration)
 (call_expression)
] @function.builtin

[
 (true)
 (false)
] @constant.builtin.boolean
(null) @constant.builtin

[
 "("
 ")"
 "["
 "]"
 "{"
 "}"
] @punctuation.bracket

[
 ":" 
 ","
] @punctuation.delimiter

[
 "="
 "@"
 "@@"
 (binary_expression)
] @operator
