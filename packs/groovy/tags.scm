; Murdock's declarations for Groovy, Gradle scripts and Jenkinsfiles.
(class_declaration name: (identifier) @name) @def.class
(interface_declaration name: (identifier) @name) @def.interface
(annotation_type_declaration name: (identifier) @name) @def.interface
(enum_declaration name: (identifier) @name) @def.enum
((method_declaration name: (identifier) @name) @def.function (#not-any-of? @name "def" "final" "static"))
; A name in quotes, as Spock's tests have, is read as a constructor called `def`.
((constructor_declaration name: (identifier) @name) @def.function (#not-eq? @name "def"))
; Where a line ends without a `;` the parser may take the next field's type for this one's name: a name is no word of
; the language, and none is written as a type is.
((field_declaration declarator: (variable_declarator name: (identifier) @name)) @def.field
  (#match? @name "^([a-z_$].*|[A-Z][A-Z0-9_]*)$") (#not-any-of? @name "def" "final" "static" "private" "protected" "public" "abstract" "synchronized" "transient" "volatile" "void" "boolean" "byte" "char" "short" "int" "long" "float" "double" "as" "in"))
(constant_declaration declarator: (variable_declarator name: (identifier) @name)) @def.constant
(function_definition name: (identifier) @name) @def.function
(enum_constant name: (identifier) @name) @def.variant
(annotation_type_element_declaration name: (identifier) @name) @def.function
((program (local_variable_declaration declarator: (variable_declarator name: (identifier) @name value: (_))) @def.constant)
  (#match? @name "^([a-z_$].*|[A-Z][A-Z0-9_]*)$") (#not-any-of? @name "def" "final" "static" "private" "protected" "public" "abstract" "synchronized" "transient" "volatile" "void" "boolean" "byte" "char" "short" "int" "long" "float" "double" "as" "in"))
; `println name` is read as a declaration too: one without a value has a type that is written as one, or none.
((program (local_variable_declaration !type declarator: (variable_declarator name: (identifier) @name !value)) @def.constant)
  (#match? @name "^([a-z_$].*|[A-Z][A-Z0-9_]*)$") (#not-any-of? @name "def" "final" "static" "private" "protected" "public" "abstract" "synchronized" "transient" "volatile" "void" "boolean" "byte" "char" "short" "int" "long" "float" "double" "as" "in"))
((program (local_variable_declaration type: [(integral_type) (floating_point_type) (boolean_type) (array_type) (generic_type)] declarator: (variable_declarator name: (identifier) @name !value)) @def.constant)
  (#match? @name "^([a-z_$].*|[A-Z][A-Z0-9_]*)$") (#not-any-of? @name "def" "final" "static" "private" "protected" "public" "abstract" "synchronized" "transient" "volatile" "void" "boolean" "byte" "char" "short" "int" "long" "float" "double" "as" "in"))
((program (local_variable_declaration type: (type_identifier) @word declarator: (variable_declarator name: (identifier) @name !value)) @def.constant)
  (#match? @word "^[A-Z]") (#match? @name "^([a-z_$].*|[A-Z][A-Z0-9_]*)$") (#not-any-of? @name "def" "final" "static" "private" "protected" "public" "abstract" "synchronized" "transient" "volatile" "void" "boolean" "byte" "char" "short" "int" "long" "float" "double" "as" "in"))
; The parser reads `trait Fly { … }` and Gradle's `task hello { … }` as a call with a block after it.
((juxt_function_call name: (identifier) @word args: (argument_list . (identifier) @name)) @def.trait (#eq? @word "trait"))
((juxt_function_call name: (identifier) @word args: (argument_list . (identifier) @name)) @def.function (#eq? @word "task"))

; What a type extends or implements, by the type as written: `@base` on each.
(class_declaration name: (identifier) @name superclass: (superclass (_) @base)) @def.class
(class_declaration name: (identifier) @name interfaces: (super_interfaces (type_list (_) @base))) @def.class
(enum_declaration name: (identifier) @name interfaces: (super_interfaces (type_list (_) @base))) @def.enum
(interface_declaration name: (identifier) @name (extends_interfaces (type_list (_) @base))) @def.interface
