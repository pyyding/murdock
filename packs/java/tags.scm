
(class_declaration name: (identifier) @name) @def.class
(record_declaration name: (identifier) @name) @def.class
(interface_declaration name: (identifier) @name) @def.interface
(annotation_type_declaration name: (identifier) @name) @def.interface
(enum_declaration name: (identifier) @name) @def.enum
(method_declaration name: (identifier) @name) @def.function
(constructor_declaration name: (identifier) @name) @def.function
(compact_constructor_declaration name: (identifier) @name) @def.function
(field_declaration declarator: (variable_declarator name: (identifier) @name)) @def.field
(constant_declaration declarator: (variable_declarator name: (identifier) @name)) @def.constant
(enum_constant name: (identifier) @name) @def.variant
(record_declaration parameters: (formal_parameters (formal_parameter name: (identifier) @name) @def.field))
(annotation_type_element_declaration name: (identifier) @name) @def.function

; What a type extends or implements, by the type as written: `@base` on each.
(class_declaration name: (identifier) @name superclass: (superclass (_) @base)) @def.class
(class_declaration name: (identifier) @name interfaces: (super_interfaces (type_list (_) @base))) @def.class
(record_declaration name: (identifier) @name interfaces: (super_interfaces (type_list (_) @base))) @def.class
(enum_declaration name: (identifier) @name interfaces: (super_interfaces (type_list (_) @base))) @def.enum
(interface_declaration name: (identifier) @name (extends_interfaces (type_list (_) @base))) @def.interface
