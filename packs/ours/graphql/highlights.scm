; Murdock's own: the grammar comes without any.
(named_type (name) @type)
(object_type_definition (name) @type)
(interface_type_definition (name) @type)
(input_object_type_definition (name) @type)
(enum_type_definition (name) @type)
(union_type_definition (name) @type)
(scalar_type_definition (name) @type)
(field_definition (name) @property)
(field (name) @property)
(field (alias (name) @property))
(object_field (name) @property)
(enum_value (name) @constant)
(input_value_definition (name) @variable.parameter)
(argument (name) @variable.parameter)
(variable) @variable
(operation_definition (name) @function)
(fragment_name (name) @function)
(directive) @attribute
(directive_definition "@" @attribute (name) @attribute)
(string_value) @string
[ (int_value) (float_value) ] @number
[ (boolean_value) (null_value) ] @constant
(comment) @comment
[
  "query" "mutation" "subscription" "fragment" "scalar" "input" "extend" "directive" "schema" "on" "repeatable"
  "implements" "enum" "union" "type" "interface"
] @keyword
[ "(" ")" "[" "]" "{" "}" ] @punctuation.bracket
[ "=" "|" "&" "!" "..." ] @operator
":" @punctuation.delimiter
