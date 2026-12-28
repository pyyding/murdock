; Murdock's declarations for Lua: functions however they are named, what a file holds, what it puts in a table, and the
; keys of a table it declares.
(function_declaration name: [(identifier) @name (dot_index_expression field: (identifier) @name)]) @def.function
(function_declaration name: (method_index_expression method: (identifier) @name)) @def.method
(assignment_statement
  (variable_list . name: [(identifier) @name (dot_index_expression field: (identifier) @name)])
  (expression_list . value: (function_definition))) @def.function
(field name: (identifier) @name value: (function_definition)) @def.function
(chunk (assignment_statement (variable_list name: (identifier) @name)) @def.constant)
(chunk (variable_declaration (assignment_statement (variable_list name: (identifier) @name)) @def.constant))
(chunk (assignment_statement (variable_list name: (dot_index_expression field: (identifier) @name))) @def.constant)
(field name: (identifier) @name) @def.key
