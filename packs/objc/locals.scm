; Scopes and the locals declared in them (`intel::facts`), with a local's written type where
; one is written.

[
  (method_definition)
  (function_definition)
  (block_literal)
  (compound_statement)
  (for_statement)
  (catch_clause)
] @local.scope

(parameter_declaration
  type: (_) @local.type
  declarator: [
    (identifier) @local.definition
    (pointer_declarator declarator: (identifier) @local.definition)
  ])

(declaration
  type: (_) @local.type
  declarator: [
    (identifier) @local.definition
    (pointer_declarator declarator: (identifier) @local.definition)
    (init_declarator
      declarator: [
        (identifier) @local.definition
        (pointer_declarator declarator: (identifier) @local.definition)
      ])
  ])

; Those written in other ways: `char *argv[]`, `int (*run)(void)`, `struct item **all`.
(pointer_declarator
  declarator: (identifier) @local.definition)

(array_declarator
  declarator: (identifier) @local.definition)

(method_parameter
  (method_type (type_name . (_) @local.type))
  (identifier) @local.definition)

(for_statement
  type: (_) @local.type
  (pointer_declarator
    declarator: (identifier) @local.definition))

; A name that is one of something else, whatever variable is called the same.
(message_expression
  method: (identifier) @part)
