; Murdock's declarations for Zig. A type is the value of a constant: `const Box = struct { … };`.
(function_declaration name: (identifier) @name) @def.function
[
  (source_file (variable_declaration . (identifier) @name) @def.constant)
  (struct_declaration (variable_declaration . (identifier) @name) @def.constant)
  (enum_declaration (variable_declaration . (identifier) @name) @def.constant)
  (union_declaration (variable_declaration . (identifier) @name) @def.constant)
  (opaque_declaration (variable_declaration . (identifier) @name) @def.constant)
]
(variable_declaration . (identifier) @name (struct_declaration)) @def.struct
(variable_declaration . (identifier) @name (opaque_declaration)) @def.struct
(variable_declaration . (identifier) @name (union_declaration)) @def.struct
(variable_declaration . (identifier) @name (enum_declaration)) @def.enum
(variable_declaration . (identifier) @name (error_set_declaration)) @def.enum
(source_file (container_field name: (identifier) @name) @def.field)
(struct_declaration (container_field name: (identifier) @name) @def.field)
(union_declaration (container_field name: (identifier) @name) @def.variant)
(enum_declaration (container_field name: (identifier) @name) @def.variant)
(error_set_declaration (identifier) @name @def.variant)
