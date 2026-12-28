; Scopes and the locals declared in them (`intel::facts`), with a local's written type and the
; value it starts as.

[
  (function_declaration)
  (init_declaration)
  (lambda_literal)
  (computed_property)
  (switch_entry)
] @local.scope

(property_declaration
  name: (pattern
    bound_identifier: (simple_identifier) @local.definition)
  (type_annotation
    (_) @local.type)?
  value: (_)? @local.value)

(parameter
  (simple_identifier) @local.definition)

; What a case takes out of an enum: `case .fold(let plan, _)`, `case let .fold(plan, _)`. The value
; that is matched says which enum it is.
(switch_statement
  expr: (_) @local.from
  (switch_entry
    (switch_pattern
      (pattern
        (simple_identifier) @local.of
        (pattern bound_identifier: (simple_identifier) @local.part)) @local.parts)))

(switch_statement
  expr: (_) @local.from
  (switch_entry
    (switch_pattern
      (pattern
        (value_binding_pattern)
        (simple_identifier) @local.of
        (pattern . (simple_identifier) @local.part .)) @local.parts)))

(enum_entry
  name: (simple_identifier) @holder
  .
  data_contents: (enum_type_parameters
    name: (_) @held))

; What a function returns.
([
  (function_declaration
    name: (simple_identifier) @gives.of
    name: [(user_type) (optional_type)] @gives)
  (protocol_function_declaration
    name: (simple_identifier) @gives.of
    name: [(user_type) (optional_type)] @gives)
])

; `if let plan = shop.plan()`, `guard let plan = shop.plan() else`.
([
  (if_statement
    bound_identifier: (simple_identifier) @local.definition
    .
    "="
    .
    condition: (_) @local.value)
  (guard_statement
    bound_identifier: (simple_identifier) @local.definition
    .
    "="
    .
    condition: (_) @local.value)
])
