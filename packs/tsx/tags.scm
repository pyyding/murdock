
(function_declaration name: (identifier) @name) @def.function
(generator_function_declaration name: (identifier) @name) @def.function
(class_declaration name: (_) @name) @def.class
(method_definition name: (_) @name) @def.function
(variable_declarator name: (identifier) @name value: [(arrow_function) (function_expression)]) @def.function
(pair key: (property_identifier) @name value: [(arrow_function) (function_expression)]) @def.function
(program (lexical_declaration (variable_declarator name: (identifier) @name) @def.constant))
(export_statement (lexical_declaration (variable_declarator name: (identifier) @name) @def.constant))
; A typing's `declare const loadStripe: …` and `declare var x: …` (a `.d.ts`, `intel::deps`).
(ambient_declaration (lexical_declaration (variable_declarator name: (identifier) @name) @def.constant))
(ambient_declaration (variable_declaration (variable_declarator name: (identifier) @name) @def.constant))

(program (variable_declaration (variable_declarator name: (identifier) @name) @def.constant))
(export_statement (variable_declaration (variable_declarator name: (identifier) @name) @def.constant))
; A key of an object a file declares at its top, however deep: `routes.home.title`.
(pair key: (property_identifier) @name) @def.key

(abstract_class_declaration name: (_) @name) @def.class
(interface_declaration name: (_) @name) @def.interface
(type_alias_declaration name: (_) @name) @def.type
(enum_declaration name: (_) @name) @def.enum
(enum_assignment name: (_) @name) @def.variant
(enum_body name: (_) @name @def.variant)
(function_signature name: (_) @name) @def.function
(method_signature name: (_) @name) @def.function
(abstract_method_signature name: (_) @name) @def.function
(public_field_definition name: (_) @name) @def.field
(property_signature name: (_) @name) @def.field
; A constructor's parameter that is a field too: `constructor(private http: HttpClient)`.
(required_parameter [(accessibility_modifier) (override_modifier) "readonly"] pattern: (identifier) @name) @def.member
(optional_parameter [(accessibility_modifier) (override_modifier) "readonly"] pattern: (identifier) @name) @def.member
(internal_module name: (_) @name) @def.module

; What a class extends or implements, and what an interface extends: `@base` on each.
(class_declaration name: (_) @name (class_heritage (extends_clause value: (_) @base))) @def.class
(class_declaration name: (_) @name (class_heritage (implements_clause (_) @base))) @def.class
(abstract_class_declaration name: (_) @name (class_heritage (extends_clause value: (_) @base))) @def.class
(abstract_class_declaration name: (_) @name (class_heritage (implements_clause (_) @base))) @def.class
(interface_declaration name: (_) @name (extends_type_clause type: (_) @base)) @def.interface
