; What each reference does (`intel::facts`): calls, constructions, writes, names handed to a
; call, member reads and names used as types. A composite literal (`Svc{…}`) makes a `Svc`.

(call_expression
  function: (identifier) @name
  arguments: (argument_list) @arguments) @call

(call_expression
  function: (selector_expression
    operand: (_) @receiver
    field: (field_identifier) @name)
  arguments: (argument_list) @arguments) @call

(composite_literal
  type: (type_identifier) @name) @construct

(composite_literal
  type: (qualified_type
    name: (type_identifier) @name)) @construct

(assignment_statement
  left: (expression_list
    (selector_expression
      operand: (_) @receiver
      field: (field_identifier) @name))
  right: (expression_list (_) @value)) @write

(assignment_statement
  left: (expression_list
    (identifier) @name)
  right: (expression_list (_) @value)) @write

(argument_list
  (identifier) @pass)

(argument_list
  (selector_expression
    operand: (_) @receiver
    field: (field_identifier) @name) @pass)

(argument_list
  (composite_literal
    body: (literal_value
      [(literal_element (identifier) @pass)
       (keyed_element (literal_element) (literal_element (identifier) @pass))])))

(selector_expression
  operand: (_) @receiver
  field: (field_identifier) @name) @read

(type_identifier) @type

; The object the code runs on; expressions that are what they hold; arguments that stand for any
; number; and what belongs to its type rather than to each object made.

[
  (parenthesized_expression (_) @wrapped)
  (unary_expression operator: "&" operand: (_) @wrapped)
] @wrapper

(variadic_argument) @spread
