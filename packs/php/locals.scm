; Scopes and the locals declared in them (`intel::facts`), with a local's written type where
; one is written.

; A function knows nothing of the variables around it.
[
  (function_definition)
  (method_declaration)
] @local.scope.closed

[
  (program)
  (anonymous_function)
  (arrow_function)
] @local.scope

(simple_parameter
  type: (_)? @local.type
  name: (variable_name) @local.definition)

(variadic_parameter
  name: (variable_name) @local.definition)

(assignment_expression
  left: [
    (variable_name) @local.definition
    (list_literal (variable_name) @local.definition)
  ])

(foreach_statement
  (_)
  .
  [
    (variable_name) @local.definition
    (by_ref (variable_name) @local.definition)
    (pair (variable_name) @local.definition)
    (pair (by_ref (variable_name) @local.definition))
    (list_literal (variable_name) @local.definition)
  ])

(catch_clause
  type: (_) @local.type
  name: (variable_name) @local.definition)

(static_variable_declaration
  name: (variable_name) @local.definition)
