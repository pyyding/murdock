; Murdock's declarations for shell scripts: functions, and the variables a script sets outside of them.
(function_definition name: (word) @name) @def.function
(program (variable_assignment name: (variable_name) @name) @def.constant)
(program (list (variable_assignment name: (variable_name) @name) @def.constant))
(program (if_statement (variable_assignment name: (variable_name) @name) @def.constant))
(program (if_statement (elif_clause (variable_assignment name: (variable_name) @name) @def.constant)))
(program (if_statement (else_clause (variable_assignment name: (variable_name) @name) @def.constant)))
(program (declaration_command (variable_assignment name: (variable_name) @name) @def.constant))
; These outlive the function they are written in.
(declaration_command ["export" "readonly"] (variable_assignment name: (variable_name) @name) @def.constant)
