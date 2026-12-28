; Scopes and the locals declared in them (`intel::facts`), with a local's written type and the
; value it starts as.

[
  (function_declaration)
  (lambda_literal)
  (anonymous_function)
] @local.scope

(property_declaration
  (variable_declaration
    (simple_identifier) @local.definition
    (user_type)? @local.type)
  (_) @local.value)

(property_declaration
  (variable_declaration
    (simple_identifier) @local.definition
    (user_type)? @local.type))

(parameter
  (simple_identifier) @local.definition
  (user_type) @local.type)

(lambda_parameters
  (variable_declaration
    (simple_identifier) @local.definition))

; `val (plan, words) = fold`: what the data class holds, in order.
(property_declaration
  (multi_variable_declaration
    (variable_declaration
      (simple_identifier) @local.part)) @local.parts
  .
  (_) @local.from)

(lambda_parameters
  (multi_variable_declaration
    (variable_declaration
      (simple_identifier) @local.part)))

(class_declaration
  (type_identifier) @holder
  (primary_constructor
    (class_parameter
      (simple_identifier) @held.name
      .
      (_) @held)))

; What a function returns.
(function_declaration
  (simple_identifier) @gives.of
  (function_value_parameters)
  .
  [(user_type) (nullable_type)] @gives)
