; Scopes and the locals declared in them (`intel::facts`), with a local's written type where
; one is written.

(function_definition) @local.scope

(parameter
  name: (identifier) @local.definition)

(binary_operator
  lhs: (identifier) @local.definition
  operator: ["<-" "="])

(binary_operator
  operator: "->"
  rhs: (identifier) @local.definition)

(for_statement
  variable: (identifier) @local.definition)

; A name that is one of something else, whatever variable is called the same.
(extract_operator
  rhs: (identifier) @part)
