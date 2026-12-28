; Scopes and the locals declared in them (`intel::facts`), with a local's written type and the
; value it starts as.

[
  (function_declaration)
  (method_declaration)
  (func_literal)
] @local.scope

(parameter_declaration
  name: (identifier) @local.definition
  type: (_) @local.type)

(short_var_declaration
  left: (expression_list
    (identifier) @local.definition))

; Each name has the value at its own place: `a, b := x, y`.
(short_var_declaration
  left: (expression_list . (identifier) @local.definition)
  right: (expression_list . (_) @local.value))

(short_var_declaration
  left: (expression_list . (_) . (identifier) @local.definition)
  right: (expression_list . (_) . (_) @local.value))

(short_var_declaration
  left: (expression_list . (_) . (_) . (identifier) @local.definition)
  right: (expression_list . (_) . (_) . (_) @local.value))

(var_spec
  name: (identifier) @local.definition
  type: (_)? @local.type
  value: (expression_list (_) @local.value)?)
