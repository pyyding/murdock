; Scopes and the locals declared in them (`intel::facts`), with a local's written type and the
; value it starts as.

[
  (function_definition)
  (lambda)
  (case_clause)
] @local.scope

(parameters
  (identifier) @local.definition)

(parameters
  (typed_parameter
    (identifier) @local.definition
    type: (type) @local.type))

(parameters
  (default_parameter
    name: (identifier) @local.definition))

(parameters
  (typed_default_parameter
    name: (identifier) @local.definition
    type: (type) @local.type))

(lambda_parameters
  (identifier) @local.definition)

(assignment
  left: (identifier) @local.definition
  type: (type)? @local.type
  right: (_)? @local.value)

; What a case takes out of an object: `case Fold(plan, _)`, `case Fold(plan=it)`.
(class_pattern
  (dotted_name) @local.of
  (case_pattern
    (dotted_name . (identifier) @local.part .))) @local.parts

(class_pattern
  (dotted_name) @local.of
  (case_pattern
    (keyword_pattern
      (identifier) @local.slot
      (dotted_name . (identifier) @local.part .))))

(class_definition
  name: (identifier) @holder
  body: (block
    (expression_statement
      (assignment
        left: (identifier) @held.name
        type: (type) @held))))

; What a function returns.
(function_definition
  name: (identifier) @gives.of
  return_type: (type) @gives)
