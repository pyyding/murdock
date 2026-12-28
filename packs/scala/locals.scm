; Scopes and the locals declared in them (`intel::facts`), with a local's written type where
; one is written.

[
  (function_definition)
  (lambda_expression)
  (for_expression)
  (case_clause)
  (block)
] @local.scope

(parameter
  name: (identifier) @local.definition
  type: (_) @local.type)

(binding
  name: (identifier) @local.definition
  type: (_)? @local.type)

(lambda_expression
  parameters: (identifier) @local.definition)

[
  (val_definition
    pattern: (identifier) @local.definition
    type: (_)? @local.type
    value: (_) @local.value)
  (var_definition
    pattern: (identifier) @local.definition
    type: (_)? @local.type
    value: (_) @local.value)
]

; A name with a capital in a pattern is a value to compare with, `case None`.
((identifier) @local.apart
  (#match? @local.apart "^[A-Z]"))

(stable_type_identifier) @local.apart

(stable_identifier) @local.apart

(enumerator
  .
  (_) @local.pattern)

(case_clause
  pattern: (_) @local.pattern)

[
  (val_definition pattern: (tuple_pattern) @local.pattern)
  (var_definition pattern: (tuple_pattern) @local.pattern)
  (val_definition pattern: (case_class_pattern) @local.pattern)
]

(typed_pattern
  pattern: (identifier) @local.definition
  type: (_) @local.type)

; A name that is one of something else, whatever variable is called the same.
(arguments
  (assignment_expression
    left: (identifier) @part))
