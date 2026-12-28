; Murdock's declarations for Julia.
(module_definition name: (identifier) @name @def.module)
(struct_definition (type_head (identifier) @name)) @def.struct
(struct_definition (type_head (parametrized_type_expression . (identifier) @name))) @def.struct
(struct_definition (type_head (binary_expression . (identifier) @name (operator) (_) @base))) @def.struct
(struct_definition (type_head (binary_expression . (parametrized_type_expression . (identifier) @name) (operator) (_) @base))) @def.struct
(abstract_definition (type_head (identifier) @name)) @def.interface
(abstract_definition (type_head (parametrized_type_expression . (identifier) @name))) @def.interface
(abstract_definition (type_head (binary_expression . (identifier) @name (operator) (_) @base))) @def.interface
(abstract_definition (type_head (binary_expression . (parametrized_type_expression . (identifier) @name) (operator) (_) @base))) @def.interface
(primitive_definition (type_head (identifier) @name)) @def.struct
(primitive_definition (type_head (parametrized_type_expression . (identifier) @name))) @def.struct
(primitive_definition (type_head (binary_expression . (identifier) @name (operator) (_) @base))) @def.struct
(primitive_definition (type_head (binary_expression . (parametrized_type_expression . (identifier) @name) (operator) (_) @base))) @def.struct
(struct_definition (block (identifier) @name @def.field))
(struct_definition (block (typed_expression . (identifier) @name) @def.field))
(struct_definition (block (assignment . (identifier) @name) @def.field))
(struct_definition (block (assignment . (typed_expression . (identifier) @name)) @def.field))
(struct_definition (block (const_statement [(identifier) @name (typed_expression . (identifier) @name)]) @def.field))
; A function, `f(x) = …` too, and what it adds to one of another module: `Base.show(io, x)`.
(function_definition (signature (call_expression . (identifier) @name))) @def.function
(function_definition (signature (typed_expression . (call_expression . (identifier) @name)))) @def.function
(function_definition (signature (where_expression . (call_expression . (identifier) @name)))) @def.function
(function_definition (signature (where_expression . (typed_expression . (call_expression . (identifier) @name))))) @def.function
(function_definition (signature (where_expression . (where_expression . (call_expression . (identifier) @name))))) @def.function
(assignment . (call_expression . (identifier) @name)) @def.function
(assignment . (typed_expression . (call_expression . (identifier) @name))) @def.function
(assignment . (where_expression . (call_expression . (identifier) @name))) @def.function
(assignment . (where_expression . (typed_expression . (call_expression . (identifier) @name)))) @def.function
(assignment . (where_expression . (where_expression . (call_expression . (identifier) @name)))) @def.function
(macro_definition (signature (call_expression . (identifier) @name))) @def.macro
(function_definition (signature (call_expression . (field_expression (identifier) @name .)))) @def.function
(function_definition (signature (typed_expression . (call_expression . (field_expression (identifier) @name .))))) @def.function
(function_definition (signature (where_expression . (call_expression . (field_expression (identifier) @name .))))) @def.function
(function_definition (signature (where_expression . (typed_expression . (call_expression . (field_expression (identifier) @name .)))))) @def.function
(function_definition (signature (where_expression . (where_expression . (call_expression . (field_expression (identifier) @name .)))))) @def.function
(assignment . (call_expression . (field_expression (identifier) @name .))) @def.function
(assignment . (typed_expression . (call_expression . (field_expression (identifier) @name .)))) @def.function
(assignment . (where_expression . (call_expression . (field_expression (identifier) @name .)))) @def.function
(assignment . (where_expression . (typed_expression . (call_expression . (field_expression (identifier) @name .))))) @def.function
(assignment . (where_expression . (where_expression . (call_expression . (field_expression (identifier) @name .))))) @def.function
(macro_definition (signature (call_expression . (field_expression (identifier) @name .)))) @def.macro
(function_definition (signature (identifier) @name)) @def.function
; What a file or a module holds.
(source_file (assignment . (identifier) @name) @def.constant)
(source_file (assignment . (typed_expression . (identifier) @name)) @def.constant)
(module_definition (block (assignment . (identifier) @name) @def.constant))
(module_definition (block (assignment . (typed_expression . (identifier) @name)) @def.constant))
(const_statement (assignment . (identifier) @name)) @def.constant
(const_statement (assignment . (typed_expression . (identifier) @name))) @def.constant
(global_statement (assignment . (identifier) @name)) @def.constant
; `@enum Color Red Blue=2`
((macrocall_expression (macro_identifier (identifier) @macro) (macro_argument_list . [(identifier) @name (typed_expression . (identifier) @name)])) @def.enum (#eq? @macro "enum"))
((macrocall_expression (macro_identifier (identifier) @macro) (macro_argument_list . (_) [(identifier) @name @def.variant (assignment . (identifier) @name) @def.variant])) (#eq? @macro "enum"))
((macrocall_expression (macro_identifier (identifier) @macro) (macro_argument_list . (_) (compound_statement (block [(identifier) @name @def.variant (assignment . (identifier) @name) @def.variant])))) (#eq? @macro "enum"))
