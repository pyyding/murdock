; Scopes and the locals declared in them (`intel::facts`), with a local's written type where
; one is written.

[
  (function_definition)
  (lambda_expression)
  (compound_statement)
  (for_statement)
  (for_range_loop)
  (if_statement)
  (while_statement)
  (catch_clause)
] @local.scope

(parameter_declaration
  type: (_) @local.type
  declarator: [
    (identifier) @local.definition
    (pointer_declarator declarator: (identifier) @local.definition)
    (reference_declarator (identifier) @local.definition)
  ])

(declaration
  type: (_) @local.type
  declarator: [
    (identifier) @local.definition
    (pointer_declarator declarator: (identifier) @local.definition)
    (reference_declarator (identifier) @local.definition)
    (init_declarator
      declarator: [
        (identifier) @local.definition
        (pointer_declarator declarator: (identifier) @local.definition)
        (reference_declarator (identifier) @local.definition)
      ])
  ])

; Those written in other ways: `char *argv[]`, `int (*run)(void)`, `struct item **all`.
(pointer_declarator
  declarator: (identifier) @local.definition)

(array_declarator
  declarator: (identifier) @local.definition)

(optional_parameter_declaration
  type: (_) @local.type
  declarator: (identifier) @local.definition)

(for_range_loop
  type: (_) @local.type
  declarator: [
    (identifier) @local.definition
    (pointer_declarator declarator: (identifier) @local.definition)
    (reference_declarator (identifier) @local.definition)
  ])

(structured_binding_declarator
  (identifier) @local.definition)

(lambda_capture_initializer
  left: (identifier) @local.definition)
