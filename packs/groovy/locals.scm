; Scopes and the locals declared in them (`intel::facts`), with a local's written type where
; one is written.

[
  (method_declaration)
  (constructor_declaration)
  (function_definition)
  (closure)
  (lambda_expression)
  (block)
  (enhanced_for_statement)
  (for_statement)
  (catch_clause)
] @local.scope

(local_variable_declaration
  type: (_)? @local.type
  declarator: (variable_declarator
    name: (identifier) @local.definition
    value: (_) @local.value))

; `println name` is read as a declaration too: one without a value has a type that is written as one, or none.
(local_variable_declaration
  !type
  declarator: (variable_declarator
    name: (identifier) @local.definition
    !value))

(local_variable_declaration
  type: [
    (integral_type)
    (floating_point_type)
    (boolean_type)
    (array_type)
    (generic_type)
  ] @local.type
  declarator: (variable_declarator
    name: (identifier) @local.definition
    !value))

(local_variable_declaration
  type: (type_identifier) @local.type
  declarator: (variable_declarator
    name: (identifier) @local.definition
    !value)
  (#match? @local.type "^[A-Z]"))

(formal_parameter
  type: (_)? @local.type
  name: (identifier) @local.definition)

; One without a type is read as a type without a name.
(formal_parameter
  type: (type_identifier) @local.definition
  name: (identifier) @_none
  (#eq? @_none ""))

(enhanced_for_statement
  type: (_)? @local.type
  name: (identifier) @local.definition)

(lambda_expression
  parameters: [
    (identifier) @local.definition
    (inferred_parameters (identifier) @local.definition)
  ])

(catch_formal_parameter
  (catch_type (_) @local.type)
  name: (identifier) @local.definition)

; A name that is one of something else, whatever variable is called the same.
(map_item
  key: (identifier) @part)
