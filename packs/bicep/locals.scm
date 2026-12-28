; Scopes and the locals declared in them (`intel::facts`), with a local's written type where
; one is written.

[
  (for_statement)
  (lambda_expression)
] @local.scope

(for_statement
  initializer: (identifier) @local.definition)

(loop_variable) @local.definition

(loop_enumerator) @local.definition

(lambda_expression
  .
  (identifier) @local.definition)

; A name that is one of something else, whatever variable is called the same.
(object_property
  .
  (identifier) @part)
