; Murdock's declarations for Swift: each definition spans its own node, so methods nest in
; their type and not in one another.
(class_declaration name: (type_identifier) @name) @def.class
(protocol_declaration name: (type_identifier) @name) @def.interface
(function_declaration name: (simple_identifier) @name) @def.function
(protocol_function_declaration name: (simple_identifier) @name) @def.function
(init_declaration "init" @name) @def.function
(property_declaration name: (pattern (simple_identifier) @name)) @def.field
(protocol_property_declaration name: (pattern (simple_identifier) @name)) @def.field
(enum_entry name: (simple_identifier) @name) @def.variant
(typealias_declaration name: (type_identifier) @name) @def.type
(associatedtype_declaration name: (type_identifier) @name) @def.type

; What a type inherits or conforms to: `@base` on each inheritance specifier.
(class_declaration name: (type_identifier) @name (inheritance_specifier inherits_from: (_) @base)) @def.class
(protocol_declaration name: (type_identifier) @name (inheritance_specifier inherits_from: (_) @base)) @def.interface

; An extension is the extended type's container, as Rust's `impl` is: what it declares nests in
; it, so `StatusEditor.MainView(…)` names the walked `MainView` through the type it sits in.
(class_declaration name: (user_type (type_identifier) @name .)) @def.impl
(class_declaration name: (user_type (type_identifier) @name .) (inheritance_specifier inherits_from: (_) @base)) @def.impl
