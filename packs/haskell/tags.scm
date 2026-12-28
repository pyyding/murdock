; Murdock's declarations for Haskell.
(class name: (name) @name) @def.trait
(type_synonym name: (name) @name) @def.type
(data_type name: (name) @name) @def.type
(newtype name: (name) @name) @def.type
(type_family name: (name) @name) @def.type
(data_family name: (name) @name) @def.type
; What a value is made with, `Red` of `data Color = Red`, and its fields.
(data_constructor (record name: (constructor) @name @def.variant))
(data_constructor (prefix name: (constructor) @name @def.variant))
(gadt_constructor name: (constructor) @name @def.variant)
(newtype_constructor name: (constructor) @name @def.variant)
(field name: (field_name (variable) @name)) @def.field
(pattern_synonym (equation synonym: (apply function: (constructor) @name))) @def.function
; What a class asks for, and what a file declares with a type.
(class_declarations (signature name: (variable) @name) @def.function)
(class_declarations (signature names: (binding_list (variable) @name)) @def.function)
(declarations (signature name: (variable) @name) @def.function)
(declarations (signature names: (binding_list (variable) @name)) @def.function)
(foreign_import (signature name: (variable) @name)) @def.function
; A function without a type is declared by the first of its clauses: what stands before it is no clause of its own.
(declarations . (function name: (variable) @name) @def.function)
(declarations [(signature name: (variable) @before) (function name: (variable) @before) (bind name: (variable) @before)] . (function name: (variable) @name) @def.function (#not-eq? @before @name))
(declarations [(comment) (haddock) (pragma) (cpp) (type_synonym) (data_type) (newtype) (class) (instance) (fixity) (foreign_import) (deriving_instance) (type_family) (type_instance) (data_family) (data_instance) (pattern_synonym) (top_splice) (default_types) (kind_signature) (role_annotation)] . (function name: (variable) @name) @def.function)
(declarations . (bind name: (variable) @name) @def.constant)
(declarations [(signature name: (variable) @before) (function name: (variable) @before) (bind name: (variable) @before)] . (bind name: (variable) @name) @def.constant (#not-eq? @before @name))
(declarations [(comment) (haddock) (pragma) (cpp) (type_synonym) (data_type) (newtype) (class) (instance) (fixity) (foreign_import) (deriving_instance) (type_family) (type_instance) (data_family) (data_instance) (pattern_synonym) (top_splice) (default_types) (kind_signature) (role_annotation)] . (bind name: (variable) @name) @def.constant)
