; What each reference does (`intel::facts`): calls, constructions, writes, names handed to a
; call, member reads.

(invocation_expression
  function: [
    (identifier) @name
    (generic_name . (identifier) @name)
  ]
  arguments: (argument_list) @arguments) @call

(invocation_expression
  function: (member_access_expression
    expression: _ @receiver
    name: [
      (identifier) @name
      (generic_name . (identifier) @name)
    ])
  arguments: (argument_list) @arguments) @call

(invocation_expression
  function: (conditional_access_expression
    condition: (_) @receiver
    (member_binding_expression
      name: [
        (identifier) @name
        (generic_name . (identifier) @name)
      ]))
  arguments: (argument_list) @arguments) @call

(object_creation_expression
  type: [
    (identifier) @name
    (generic_name . (identifier) @name)
    (qualified_name name: (identifier) @name)
    (qualified_name name: (generic_name . (identifier) @name))
  ]
  arguments: (argument_list)? @arguments) @construct

(assignment_expression
  left: (member_access_expression
    expression: _ @receiver
    name: (identifier) @name)
  right: (_) @value) @write

(assignment_expression
  left: (element_access_expression
    expression: (member_access_expression
      expression: _ @receiver
      name: (identifier) @name))
  right: (_) @value) @write

(assignment_expression
  left: (identifier) @name
  right: (_) @value) @write

(argument
  (identifier) @pass)

(argument
  (member_access_expression
    expression: _ @receiver
    name: (identifier) @name) @pass)

(member_access_expression
  expression: _ @receiver
  name: (identifier) @name) @read

(conditional_access_expression
  condition: (_) @receiver
  (member_binding_expression
    name: (identifier) @name)) @read

(variable_declaration type: (identifier) @type)
(parameter type: (identifier) @type)
(property_declaration type: (identifier) @type)
(method_declaration returns: (identifier) @type)
(cast_expression type: (identifier) @type)
(declaration_pattern type: (identifier) @type)
(nullable_type type: (identifier) @type)
(type_argument_list (identifier) @type)
(base_list (identifier) @type)

; The object the code runs on; expressions that are what they hold; and what belongs to its type
; rather than to each object made.

[
  "this"
  "base"
] @own

[
  (await_expression (_) @wrapped)
  (parenthesized_expression (_) @wrapped)
  (postfix_unary_expression (_) @wrapped "!")
] @wrapper

(field_declaration
  (modifier "static")
  (variable_declaration
    (variable_declarator name: (identifier) @static)))
(property_declaration (modifier "static") name: (identifier) @static)
(method_declaration (modifier "static") name: (identifier) @static)
