; What each reference does (`intel::facts`): calls, constructions, writes, names handed to a
; call, member reads.

(method_invocation
  object: (_) @receiver
  name: (identifier) @name
  arguments: (argument_list) @arguments) @call

(method_invocation
  !object
  name: (identifier) @name
  arguments: (argument_list) @arguments) @call

(object_creation_expression
  type: [
    (type_identifier) @name
    (generic_type (type_identifier) @name)
    (scoped_type_identifier (type_identifier) @name .)
  ]
  arguments: (argument_list) @arguments) @construct

(assignment_expression
  left: (field_access
    object: (_) @receiver
    field: (identifier) @name)
  right: (_) @value) @write

(assignment_expression
  left: (array_access
    array: (field_access
      object: (_) @receiver
      field: (identifier) @name))
  right: (_) @value) @write

(assignment_expression
  left: (identifier) @name
  right: (_) @value) @write

(argument_list
  (identifier) @pass)

(argument_list
  (field_access
    object: (_) @receiver
    field: (identifier) @name) @pass)

(argument_list
  (method_reference
    (_) @receiver
    (identifier) @name) @pass)

(field_access
  object: (_) @receiver
  field: (identifier) @name) @read

(type_identifier) @type

; The object the code runs on; expressions that are what they hold; arguments that stand for any
; number; and what belongs to its type rather than to each object made.

[(this) (super)] @own

(parenthesized_expression (_) @wrapped) @wrapper

(field_declaration
  (modifiers "static")
  declarator: (variable_declarator name: (identifier) @static))
(method_declaration (modifiers "static") name: (identifier) @static)
