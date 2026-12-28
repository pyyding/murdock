; Murdock's declarations for Scala: the grammar's name kinds of their own for objects, values and enum cases.
(trait_definition name: (identifier) @name) @def.trait
(class_definition name: (identifier) @name) @def.class
(object_definition name: (identifier) @name) @def.class
(package_object name: (identifier) @name) @def.class
(enum_definition name: (identifier) @name) @def.enum
(simple_enum_case name: (identifier) @name) @def.variant
(full_enum_case name: (identifier) @name) @def.variant
(function_definition name: (identifier) @name) @def.function
(function_declaration name: (identifier) @name) @def.function
(type_definition name: (type_identifier) @name) @def.type
(class_definition class_parameters: (class_parameters (class_parameter name: (identifier) @name) @def.field))
(val_declaration name: (identifier) @name) @def.field
(var_declaration name: (identifier) @name) @def.field
; What a file or a type holds, and no value of a function.
(compilation_unit (val_definition pattern: [(identifier) @name (identifiers (identifier) @name) (tuple_pattern (identifier) @name)]) @def.constant)
(template_body (val_definition pattern: [(identifier) @name (identifiers (identifier) @name) (tuple_pattern (identifier) @name)]) @def.field)
(compilation_unit (var_definition pattern: [(identifier) @name (identifiers (identifier) @name) (tuple_pattern (identifier) @name)]) @def.constant)
(template_body (var_definition pattern: [(identifier) @name (identifiers (identifier) @name) (tuple_pattern (identifier) @name)]) @def.field)
(given_definition name: (identifier) @name) @def.constant

; What a type extends: `@base` on each.
(trait_definition name: (identifier) @name extend: (extends_clause [(type_identifier) @base (generic_type type: [(type_identifier) @base (stable_type_identifier (type_identifier) @base)]) (stable_type_identifier (type_identifier) @base)])) @def.trait
(class_definition name: (identifier) @name extend: (extends_clause [(type_identifier) @base (generic_type type: [(type_identifier) @base (stable_type_identifier (type_identifier) @base)]) (stable_type_identifier (type_identifier) @base)])) @def.class
(object_definition name: (identifier) @name extend: (extends_clause [(type_identifier) @base (generic_type type: [(type_identifier) @base (stable_type_identifier (type_identifier) @base)]) (stable_type_identifier (type_identifier) @base)])) @def.class
(enum_definition name: (identifier) @name extend: (extends_clause [(type_identifier) @base (generic_type type: [(type_identifier) @base (stable_type_identifier (type_identifier) @base)]) (stable_type_identifier (type_identifier) @base)])) @def.enum
