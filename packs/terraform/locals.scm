; Scopes and the locals declared in them (`intel::facts`), with a local's written type where
; one is written.

[
  (for_tuple_expr)
  (for_object_expr)
] @local.scope

(for_intro
  (identifier) @local.definition)

; A name that is one of something else, whatever variable is called the same.
(object_elem
  key: (expression
    (variable_expr (identifier) @part)))
