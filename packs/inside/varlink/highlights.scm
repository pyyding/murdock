; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
(comment) @comment

(keyword_interface) @keyword
(keyword_type) @keyword.storage.type
(keyword_method) @keyword.function
(keyword_error) @keyword.storage.type

(interface_name) @string
(method name: (_) @function)
(error name: (_) @type)
(typedef name: (_) @type)
(typeref (name) @type)
(struct_field name: (_) @variable.parameter)
(enum member: (_) @type)

[
  (bool)
  (int)
  (float)
  (string)
  (object)
  (any)
] @type.builtin

[
  "("
  ")"
  "["
  "]"
] @punctuation.bracket

[
  ","
  ":"
] @punctuation.delimiter

[
  (questionmark)
  (arrow)
] @operator
