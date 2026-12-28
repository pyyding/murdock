(class_declaration (type_identifier) @name) @def.class
(object_declaration (type_identifier) @name) @def.class
(companion_object (type_identifier)? @name) @def.class
(function_declaration (simple_identifier) @name) @def.function
(property_declaration (variable_declaration (simple_identifier) @name)) @def.constant
(class_parameter (simple_identifier) @name) @def.field
(enum_entry (simple_identifier) @name) @def.variant
(type_alias (type_identifier) @name) @def.type

; What a type extends or implements: `@base` on each delegation specifier's type.
(class_declaration (type_identifier) @name (delegation_specifier (user_type) @base)) @def.class
(class_declaration (type_identifier) @name (delegation_specifier (constructor_invocation (user_type) @base))) @def.class
(class_declaration (type_identifier) @name (delegation_specifier (explicit_delegation (user_type) @base))) @def.class
(object_declaration (type_identifier) @name (delegation_specifier (user_type) @base)) @def.class
(object_declaration (type_identifier) @name (delegation_specifier (constructor_invocation (user_type) @base))) @def.class
