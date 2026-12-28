; Scopes and the locals declared in them (`intel::facts`), with a local's written type where
; one is written.

; A method knows nothing of the variables around it, a block does.
[
  (method)
  (singleton_method)
] @local.scope.closed

[
  (program)
  (block)
  (do_block)
  (lambda)
] @local.scope

(method_parameters (identifier) @local.definition)

(lambda_parameters (identifier) @local.definition)

(block_parameters (identifier) @local.definition)

(destructured_parameter (identifier) @local.definition)

(optional_parameter name: (identifier) @local.definition)

(splat_parameter name: (identifier) @local.definition)

(keyword_parameter name: (identifier) @local.definition)

(hash_splat_parameter name: (identifier) @local.definition)

(block_parameter name: (identifier) @local.definition)

(assignment
  left: [
    (identifier) @local.definition
    (left_assignment_list (identifier) @local.definition)
  ])

(operator_assignment
  left: (identifier) @local.definition
  operator: "||=")

(for
  pattern: (identifier) @local.definition)

(exception_variable (identifier) @local.definition)

(as_pattern name: (identifier) @local.definition)

(keyword_pattern
  key: (hash_key_symbol) @local.definition
  !value)

; A name that is one of something else, whatever variable is called the same.
(pair
  key: (hash_key_symbol) @part)

(simple_symbol) @part

(call
  method: (identifier) @part)
