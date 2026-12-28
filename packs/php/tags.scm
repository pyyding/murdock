(namespace_definition
  name: (namespace_name) @name) @definition.module

(interface_declaration
  name: (name) @name) @definition.interface

(trait_declaration
  name: (name) @name) @definition.interface

(class_declaration
  name: (name) @name) @definition.class

(class_interface_clause [(name) (qualified_name)] @name) @reference.implementation

(property_declaration
  (property_element (variable_name (name) @name))) @definition.field

(function_definition
  name: (name) @name) @definition.function

(method_declaration
  name: (name) @name) @definition.function

(object_creation_expression
  [
    (qualified_name (name) @name)
    (variable_name (name) @name)
  ]) @reference.class

(function_call_expression
  function: [
    (qualified_name (name) @name)
    (variable_name (name)) @name
  ]) @reference.call

(scoped_call_expression
  name: (name) @name) @reference.call

(member_call_expression
  name: (name) @name) @reference.call

; Murdock's: constants, enums, and a constructor's parameters that are properties too.
(const_declaration (const_element . (name) @name) @def.constant)
((function_call_expression function: (name) @define arguments: (arguments . (argument (string (string_content) @name)))) @def.constant (#eq? @define "define"))
((function_call_expression function: (name) @define arguments: (arguments . (argument (encapsed_string (string_content) @name)))) @def.constant (#eq? @define "define"))
(enum_declaration name: (name) @name) @def.enum
(enum_case name: (name) @name) @def.variant
(property_promotion_parameter name: (variable_name (name) @name)) @def.member
; `self::$count` is written with its `$`.
(property_declaration (static_modifier) (property_element name: (variable_name) @name)) @def.field

; What a type extends, implements and uses: `@base` on each.
(class_declaration name: (name) @name (base_clause [(name) @base (qualified_name (name) @base)])) @def.class
(class_declaration name: (name) @name (class_interface_clause [(name) @base (qualified_name (name) @base)])) @def.class
(class_declaration name: (name) @name body: (declaration_list (use_declaration [(name) @base (qualified_name (name) @base)]))) @def.class
(interface_declaration name: (name) @name (base_clause [(name) @base (qualified_name (name) @base)])) @def.interface
(enum_declaration name: (name) @name (class_interface_clause [(name) @base (qualified_name (name) @base)])) @def.enum
