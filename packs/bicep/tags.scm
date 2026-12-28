; Murdock's declarations for Bicep.
(parameter_declaration . (identifier) @name) @def.constant
(variable_declaration . (identifier) @name) @def.constant
(output_declaration . (identifier) @name) @def.constant
(resource_declaration . (identifier) @name) @def.constant
(module_declaration . (identifier) @name) @def.module
(type_declaration . (identifier) @name) @def.type
(type_declaration (object (object_property . (identifier) @name) @def.field))
(user_defined_function name: (identifier) @name) @def.function
