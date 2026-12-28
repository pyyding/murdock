; Scopes and the locals declared in them (`intel::facts`), with a local's written type where
; one is written.

[
  (function_declaration)
  (function_definition)
  (for_statement)
  (block)
] @local.scope

(parameters
  name: (identifier) @local.definition)

(variable_declaration
  (assignment_statement
    (variable_list
      name: (identifier) @local.definition)))

(variable_declaration
  (variable_list
    name: (identifier) @local.definition))

(for_numeric_clause
  name: (identifier) @local.definition)

(for_generic_clause
  (variable_list
    name: (identifier) @local.definition))

; A name that is one of something else, whatever variable is called the same.
(method_index_expression
  method: (identifier) @part)

(field
  name: (identifier) @part)
