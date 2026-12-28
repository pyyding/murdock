; What each reference does (`intel::facts`): calls (an object is made by calling its type),
; writes, names handed to a call, member reads.

(call_expression
  (simple_identifier) @name
  (call_suffix
    (value_arguments)? @arguments
    (lambda_literal)? @more)) @call

(call_expression
  (navigation_expression
    target: (_) @receiver
    suffix: (navigation_suffix
      suffix: (simple_identifier) @name))
  (call_suffix
    (value_arguments)? @arguments
    (lambda_literal)? @more)) @call

; `a.run(x) { … }`: the closure is the outer call's suffix, and one more argument of the inner.
(call_expression
  (call_expression) @call.more
  (call_suffix
    (lambda_literal)))

(assignment
  target: (directly_assignable_expression
    (navigation_expression
      target: (_) @receiver
      suffix: (navigation_suffix
        suffix: (simple_identifier) @name)))
  result: (_) @value) @write

(assignment
  target: (directly_assignable_expression
    (simple_identifier) @name)
  result: (_) @value) @write

(value_argument
  value: (simple_identifier) @pass)

(value_argument
  value: (navigation_expression
    target: (_) @receiver
    suffix: (navigation_suffix
      suffix: (simple_identifier) @name)) @pass)

(navigation_expression
  target: (_) @receiver
  suffix: (navigation_suffix
    suffix: (simple_identifier) @name)) @read

(user_type
  (type_identifier) @type)

; The object the code runs on; expressions that are what they hold; arguments that stand for any
; number; and what belongs to its type rather than to each object made.

[(self_expression) (super_expression)] @own

[
  (try_expression expr: (_) @wrapped)
  (await_expression expr: (_) @wrapped)
  (value_argument . value: (_) @wrapped .)
] @wrapper

(property_declaration
  (modifiers (property_modifier "static"))
  name: (pattern bound_identifier: (simple_identifier) @static))
(function_declaration (modifiers (property_modifier "static")) name: (simple_identifier) @static)
