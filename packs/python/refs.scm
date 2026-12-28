; What each reference does (`intel::facts`): calls, writes, names handed to a call, member reads
; and names used as types. A call of a class makes one (`[conventions] constructs_by_call`).

(call
  function: (identifier) @name
  arguments: (argument_list) @arguments) @call

(call
  function: (attribute
    object: (_) @receiver
    attribute: (identifier) @name)
  arguments: (argument_list) @arguments) @call

(assignment
  left: (attribute
    object: (_) @receiver
    attribute: (identifier) @name)
  right: (_) @value) @write

(assignment
  left: (subscript
    value: (attribute
      object: (_) @receiver
      attribute: (identifier) @name))
  right: (_) @value) @write

(assignment
  left: (identifier) @name
  right: (_) @value) @write

(augmented_assignment
  left: (attribute
    object: (_) @receiver
    attribute: (identifier) @name)
  right: (_) @value) @write

(augmented_assignment
  left: (identifier) @name
  right: (_) @value) @write

(argument_list
  (identifier) @pass)

(argument_list
  (keyword_argument
    value: (identifier) @pass))

(argument_list
  (attribute
    object: (_) @receiver
    attribute: (identifier) @name) @pass)

(argument_list
  [(list (identifier) @pass)
   (tuple (identifier) @pass)
   (dictionary (pair value: (identifier) @pass))])

(attribute
  object: (_) @receiver
  attribute: (identifier) @name) @read

(type
  (identifier) @type)

(type
  (generic_type
    (identifier) @type))

; The object the code runs on; expressions that are what they hold; arguments that stand for any
; number; and what belongs to its type rather than to each object made.

[
  (await (_) @wrapped)
  (parenthesized_expression (_) @wrapped)
] @wrapper

[(list_splat) (dictionary_splat)] @spread
