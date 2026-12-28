; What each reference does (`intel::facts`): calls (an object is made by calling its type),
; writes, names handed to a call, member reads.

(call_expression
  (simple_identifier) @name
  (call_suffix
    (value_arguments)? @arguments
    (annotated_lambda)? @more)) @call

(call_expression
  (navigation_expression
    (_) @receiver
    (navigation_suffix
      (simple_identifier) @name))
  (call_suffix
    (value_arguments)? @arguments
    (annotated_lambda)? @more)) @call

; `a.run(x) { … }`: the closure is the outer call's suffix, and one more argument of the inner.
(call_expression
  (call_expression) @call.more
  (call_suffix
    (annotated_lambda)))

(assignment
  (directly_assignable_expression
    (_) @receiver
    (navigation_suffix
      (simple_identifier) @name))
  (_) @value) @write

(assignment
  (directly_assignable_expression
    (simple_identifier) @name)
  (_) @value) @write

(value_argument
  (simple_identifier) @pass)

(value_argument
  (callable_reference
    (simple_identifier) @name) @pass)

(value_argument
  (navigation_expression
    (_) @receiver
    (navigation_suffix
      (simple_identifier) @name)) @pass)

(navigation_expression
  (_) @receiver
  (navigation_suffix
    (simple_identifier) @name)) @read

(user_type
  (type_identifier) @type)

; The object the code runs on; expressions that are what they hold; arguments that stand for any
; number; and what belongs to its type rather than to each object made.

[(this_expression) (super_expression)] @own

[
  (parenthesized_expression (_) @wrapped)
  (value_argument . (_) @wrapped .)
] @wrapper

(spread_expression) @spread

(companion_object
  (class_body
    [
      (property_declaration (variable_declaration (simple_identifier) @static))
      (function_declaration (simple_identifier) @static)
    ]))
