; Murdock's declarations for Perl. A scalar is declared with its `$`, as it is written where it is used.
(package_statement name: (package) @name @def.module)
(subroutine_declaration_statement name: (bareword) @name) @def.function
(method_declaration_statement name: (bareword) @name) @def.method
(class_statement name: (package) @name) @def.class
((use_statement module: (package) @what (list_expression . (autoquoted_bareword) @name)) @def.constant (#eq? @what "constant"))
((use_statement module: (package) @what (anonymous_hash_expression (list_expression (autoquoted_bareword) @name @def.constant))) (#eq? @what "constant"))
; What a package shares, and what the subroutines of a file share.
(variable_declaration "our" variable: (scalar) @name) @def.constant
(source_file (expression_statement (variable_declaration "my" variable: (scalar) @name) @def.constant))
(source_file (expression_statement (assignment_expression left: (variable_declaration "my" variable: (scalar) @name) @def.constant)))
(variable_declaration "our" variable: (array (varname) @name)) @def.constant
(source_file (expression_statement (variable_declaration "my" variable: (array (varname) @name)) @def.constant))
(source_file (expression_statement (assignment_expression left: (variable_declaration "my" variable: (array (varname) @name)) @def.constant)))
(variable_declaration "our" variable: (hash (varname) @name)) @def.constant
(source_file (expression_statement (variable_declaration "my" variable: (hash (varname) @name)) @def.constant))
(source_file (expression_statement (assignment_expression left: (variable_declaration "my" variable: (hash (varname) @name)) @def.constant)))
(variable_declaration "our" variables: (scalar) @name) @def.constant
(source_file (expression_statement (variable_declaration "my" variables: (scalar) @name) @def.constant))
(source_file (expression_statement (assignment_expression left: (variable_declaration "my" variables: (scalar) @name) @def.constant)))
(variable_declaration "our" variables: (array (varname) @name)) @def.constant
(source_file (expression_statement (variable_declaration "my" variables: (array (varname) @name)) @def.constant))
(source_file (expression_statement (assignment_expression left: (variable_declaration "my" variables: (array (varname) @name)) @def.constant)))
(variable_declaration "our" variables: (hash (varname) @name)) @def.constant
(source_file (expression_statement (variable_declaration "my" variables: (hash (varname) @name)) @def.constant))
(source_file (expression_statement (assignment_expression left: (variable_declaration "my" variables: (hash (varname) @name)) @def.constant)))
; An attribute of Moose, Moo and Mojo: `has size => (is => 'rw')`.
((ambiguous_function_call_expression function: (function) @has arguments: (list_expression . (autoquoted_bareword) @name)) @def.field (#eq? @has "has"))
((ambiguous_function_call_expression function: (function) @has arguments: (list_expression . (string_literal content: (string_content) @name))) @def.field (#eq? @has "has"))
