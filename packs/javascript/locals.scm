; Scopes and the locals declared in them (`intel::facts`), with the value a local starts as.

[
  (function_declaration)
  (method_definition)
  (arrow_function)
  (function_expression)
  (generator_function_declaration)
] @local.scope

(variable_declarator
  name: (identifier) @local.definition
  value: (_)? @local.value)

(formal_parameters
  (identifier) @local.definition)

(formal_parameters
  (assignment_pattern
    left: (identifier) @local.definition))
