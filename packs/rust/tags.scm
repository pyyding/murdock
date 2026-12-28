
(function_item name: (identifier) @name) @def.function
(function_signature_item name: (identifier) @name) @def.function
(associated_type name: (type_identifier) @name) @def.type
(struct_item name: (type_identifier) @name) @def.struct
(union_item name: (type_identifier) @name) @def.struct
(enum_item name: (type_identifier) @name) @def.enum
(trait_item name: (type_identifier) @name) @def.trait
(type_item name: (type_identifier) @name) @def.type
(mod_item name: (identifier) @name) @def.module
(macro_definition name: (identifier) @name) @def.macro
(const_item name: (identifier) @name) @def.constant
(static_item name: (identifier) @name) @def.constant
(field_declaration name: (field_identifier) @name) @def.field
(enum_variant name: (identifier) @name) @def.variant
(impl_item type: (type_identifier) @name) @def.impl
(impl_item type: (generic_type type: (type_identifier) @name)) @def.impl

; What a type implements: the trait of `impl Trait for Type`, and a trait's supertraits.
(impl_item trait: (_) @base type: (type_identifier) @name) @def.impl
(impl_item trait: (_) @base type: (generic_type type: (type_identifier) @name)) @def.impl
(trait_item name: (type_identifier) @name bounds: (trait_bounds (_) @base)) @def.trait
