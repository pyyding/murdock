; Murdock's declarations for C#.
(class_declaration name: (identifier) @name) @def.class
(record_declaration name: (identifier) @name) @def.class
(struct_declaration name: (identifier) @name) @def.struct
(interface_declaration name: (identifier) @name) @def.interface
(enum_declaration name: (identifier) @name) @def.enum
(delegate_declaration name: (identifier) @name) @def.type
(method_declaration name: (identifier) @name) @def.function
(constructor_declaration name: (identifier) @name) @def.function
(local_function_statement name: (identifier) @name) @def.function
(property_declaration name: (identifier) @name) @def.field
(event_declaration name: (identifier) @name) @def.field
(field_declaration (variable_declaration (variable_declarator name: (identifier) @name) @def.field))
(event_field_declaration (variable_declaration (variable_declarator name: (identifier) @name) @def.field))
(enum_member_declaration name: (identifier) @name) @def.variant
; What a type is made with, which its body reads: `record Made(int Http)`, `class Box(IHttp http)`.
(record_declaration (parameter_list (parameter name: (identifier) @name) @def.field))
(class_declaration (parameter_list (parameter name: (identifier) @name) @def.field))
(struct_declaration (parameter_list (parameter name: (identifier) @name) @def.field))

; What a type extends or implements: `@base` on each.
(class_declaration name: (identifier) @name (base_list (_) @base)) @def.class
(record_declaration name: (identifier) @name (base_list (_) @base)) @def.class
(struct_declaration name: (identifier) @name (base_list (_) @base)) @def.struct
(interface_declaration name: (identifier) @name (base_list (_) @base)) @def.interface
