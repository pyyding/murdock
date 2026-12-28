; Scopes and the locals declared in them (`intel::facts`), with a local's written type where
; one is written.

[
  (function_declaration)
  (test_declaration)
  (block)
  (for_statement)
  (while_statement)
  (if_statement)
  (catch_expression)
  (switch_case)
  (errdefer_statement)
] @local.scope

(parameter
  name: (identifier) @local.definition
  type: (_)? @local.type)

(variable_declaration
  [
    "const"
    "var"
  ]
  .
  (identifier) @local.definition
  type: (_)? @local.type)

(payload
  (identifier) @local.definition)
