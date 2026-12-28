; What each reference does (`intel::facts`): calls, constructions, writes, names handed to a
; call, member reads.

(call_expression
  function: (identifier) @name
  arguments: (arguments) @arguments) @call

(call_expression
  function: (member_expression
    object: (_) @receiver
    property: (property_identifier) @name)
  arguments: (arguments) @arguments) @call

(new_expression
  constructor: (identifier) @name
  arguments: (arguments)? @arguments) @construct

(new_expression
  constructor: (member_expression
    property: (property_identifier) @name)
  arguments: (arguments)? @arguments) @construct

(assignment_expression
  left: (member_expression
    object: (_) @receiver
    property: (property_identifier) @name)
  right: (_) @value) @write

(assignment_expression
  left: (subscript_expression
    object: (member_expression
      object: (_) @receiver
      property: (property_identifier) @name))
  right: (_) @value) @write

(assignment_expression
  left: (identifier) @name
  right: (_) @value) @write

(augmented_assignment_expression
  left: (member_expression
    object: (_) @receiver
    property: (property_identifier) @name)
  right: (_) @value) @write

(augmented_assignment_expression
  left: (identifier) @name
  right: (_) @value) @write

(arguments
  (identifier) @pass)

(arguments
  (object
    [(shorthand_property_identifier) @pass
     (pair value: (identifier) @pass)]))

(arguments
  (object
    (pair
      value: (member_expression
        object: (_) @receiver
        property: (property_identifier) @name) @pass)))

(arguments
  (array (identifier) @pass))

(arguments
  (array
    (member_expression
      object: (_) @receiver
      property: (property_identifier) @name) @pass))

(arguments
  (member_expression
    object: (_) @receiver
    property: (property_identifier) @name) @pass)

(member_expression
  object: (_) @receiver
  property: (property_identifier) @name) @read

(type_identifier) @type

; The object the code runs on; expressions that are what they hold; arguments that stand for any
; number; and what belongs to its type rather than to each object made.

[(this) (super)] @own

[
  (await_expression (_) @wrapped)
  (parenthesized_expression (_) @wrapped)
  (non_null_expression (_) @wrapped)
] @wrapper

(spread_element) @spread

(public_field_definition "static" name: (property_identifier) @static)
(method_definition "static" name: (property_identifier) @static)
