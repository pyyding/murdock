
(function_declaration name: (identifier) @name) @def.function
(generator_function_declaration name: (identifier) @name) @def.function
(class_declaration name: (_) @name) @def.class
(method_definition name: (_) @name) @def.function
(variable_declarator name: (identifier) @name value: [(arrow_function) (function_expression)]) @def.function
(pair key: (property_identifier) @name value: [(arrow_function) (function_expression)]) @def.function
(program (lexical_declaration (variable_declarator name: (identifier) @name) @def.constant))
(export_statement (lexical_declaration (variable_declarator name: (identifier) @name) @def.constant))
(program (variable_declaration (variable_declarator name: (identifier) @name) @def.constant))
(export_statement (variable_declaration (variable_declarator name: (identifier) @name) @def.constant))
(field_definition property: (_) @name) @def.field
; What a class's constructor sets on the object.
(class_body (method_definition
  name: (property_identifier) @constructor
  body: (statement_block (expression_statement
    (assignment_expression left: (member_expression object: (this) property: (property_identifier) @name)) @def.member)))
  (#eq? @constructor "constructor"))
; A key of an object a file declares at its top, however deep: `routes.home.title`.
(pair key: (property_identifier) @name) @def.key

; What a class extends: `@base` on the heritage.
(class_declaration name: (_) @name (class_heritage [(identifier) (member_expression)] @base)) @def.class
