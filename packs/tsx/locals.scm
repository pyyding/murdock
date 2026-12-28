; Scopes and the locals declared in them (`intel::facts`), with a local's written type and the
; value it starts as.

[
  (function_declaration)
  (method_definition)
  (arrow_function)
  (function_expression)
  (generator_function_declaration)
] @local.scope

(variable_declarator
  name: (identifier) @local.definition
  type: (type_annotation (_) @local.type)?
  value: (_)? @local.value)

(required_parameter
  pattern: (identifier) @local.definition
  type: (type_annotation (_) @local.type)?)

(optional_parameter
  pattern: (identifier) @local.definition
  type: (type_annotation (_) @local.type)?)

; What a pattern takes out of an object: `{ plan, how: it }: Props`, `const { plan } = props`.
(required_parameter
  pattern: (object_pattern (shorthand_property_identifier_pattern) @local.part @local.slot)
  type: (type_annotation [(type_identifier) (generic_type) (nested_type_identifier)] @local.of))

(required_parameter
  pattern: (object_pattern
    (pair_pattern
      key: (property_identifier) @local.slot
      value: (identifier) @local.part))
  type: (type_annotation [(type_identifier) (generic_type) (nested_type_identifier)] @local.of))

(required_parameter
  pattern: (object_pattern (shorthand_property_identifier_pattern) @local.part)
  type: (type_annotation
    (object_type
      (property_signature
        name: (property_identifier) @_name
        type: (type_annotation (_) @local.type))))
  (#eq? @_name @local.part))

(variable_declarator
  name: (object_pattern (shorthand_property_identifier_pattern) @local.part @local.slot)
  !type
  value: [(identifier) (member_expression) (this)] @local.from)

(variable_declarator
  name: (object_pattern
    (pair_pattern
      key: (property_identifier) @local.slot
      value: (identifier) @local.part))
  !type
  value: [(identifier) (member_expression) (this)] @local.from)

(variable_declarator
  name: (object_pattern (shorthand_property_identifier_pattern) @local.part @local.slot)
  type: (type_annotation [(type_identifier) (generic_type) (nested_type_identifier)] @local.of))

(interface_declaration
  name: (type_identifier) @holder
  body: (interface_body
    (property_signature
      name: (property_identifier) @held.name
      type: (type_annotation (_) @held))))

(type_alias_declaration
  name: (type_identifier) @holder
  value: (object_type
    (property_signature
      name: (property_identifier) @held.name
      type: (type_annotation (_) @held))))

(class_declaration
  name: (type_identifier) @holder
  body: (class_body
    (public_field_definition
      name: (property_identifier) @held.name
      type: (type_annotation (_) @held))))

; What a function returns, and `await`, which takes the value out of its promise.
([
  (function_declaration
    name: (identifier) @gives.of
    return_type: (type_annotation (_) @gives))
  (function_signature
    name: (identifier) @gives.of
    return_type: (type_annotation (_) @gives))
  (method_definition
    name: (property_identifier) @gives.of
    return_type: (type_annotation (_) @gives))
  (method_signature
    name: (property_identifier) @gives.of
    return_type: (type_annotation (_) @gives))
  (abstract_method_signature
    name: (property_identifier) @gives.of
    return_type: (type_annotation (_) @gives))
  (variable_declarator
    name: (identifier) @gives.of
    value: (arrow_function return_type: (type_annotation (_) @gives)))
])

(await_expression (_) @opened) @open
