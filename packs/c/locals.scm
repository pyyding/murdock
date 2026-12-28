; Scopes and the locals declared in them (`intel::facts`), with a local's written type where
; one is written.

[
  (function_definition)
  (compound_statement)
  (for_statement)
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
