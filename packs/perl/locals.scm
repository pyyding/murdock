; Scopes and the locals declared in them (`intel::facts`), with a local's written type where
; one is written.

[
  (subroutine_declaration_statement)
  (method_declaration_statement)
  (anonymous_subroutine_expression)
  (block)
  (for_statement)
] @local.scope

; `$name` is a scalar's whole name; a list's is what stands behind its `@` or `%`, as `$list[0]`
; reads it too.
(variable_declaration
  [
    (scalar) @local.definition
    (array (varname) @local.definition)
    (hash (varname) @local.definition)
  ])

(for_statement
  variable: (scalar) @local.definition)

(signature
  (_
    [
      (scalar) @local.definition
      (array (varname) @local.definition)
      (hash (varname) @local.definition)
    ]))

; A key, a sub and a method, whatever list is called the same.
[
  (autoquoted_bareword)
  (bareword)
  (function)
  (method)
] @part
