; Scopes and the locals declared in them (`intel::facts`), with a local's written type and the
; value it starts as.

[
  (method_declaration)
  (constructor_declaration)
  (lambda_expression)
  (switch_rule)
] @local.scope

(local_variable_declaration
  type: (_) @local.type
  declarator: (variable_declarator
    name: (identifier) @local.definition
    value: (_)? @local.value))

(formal_parameter
  type: (_) @local.type
  name: (identifier) @local.definition)

(enhanced_for_statement
  type: (_) @local.type
  name: (identifier) @local.definition)

(lambda_expression
  parameters: (identifier) @local.definition)

(inferred_parameters
  (identifier) @local.definition)

; Bound by a pattern, its type written: `case Fold(Plan plan, var words)`, `case Plan plan`,
; `o instanceof Plan plan`.
(record_pattern_component
  (_) @local.type
  .
  (identifier) @local.definition)

(type_pattern
  (_) @local.type
  .
  (identifier) @local.definition)

(instanceof_expression
  right: (_) @local.type
  name: (identifier) @local.definition)

; What a method returns.
(method_declaration
  type: (_) @gives
  name: (identifier) @gives.of)
