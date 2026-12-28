(module (expression_statement (assignment left: (identifier) @name) @definition.constant))

(class_definition
  name: (identifier) @name) @definition.class

(function_definition
  name: (identifier) @name) @definition.function

(call
  function: [
      (identifier) @name
      (attribute
        attribute: (identifier) @name)
  ]) @reference.call

; Murdock's: a class's attributes, those its `__init__` sets on the object, and type aliases.
(class_definition body: (block (expression_statement (assignment left: (identifier) @name) @def.field)))
(class_definition body: (block (function_definition
  name: (identifier) @init
  parameters: (parameters . (identifier) @self)
  body: (block (expression_statement
    (assignment left: (attribute object: (identifier) @on attribute: (identifier) @name)) @def.member))))
  (#eq? @init "__init__") (#eq? @on @self))
(type_alias_statement left: (type (identifier) @name)) @def.type
; What a class extends: `@base` on each, and no `metaclass=`.
(class_definition name: (identifier) @name
  superclasses: (argument_list [(identifier) (attribute) (subscript) (call)] @base)) @def.class
