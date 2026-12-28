; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
(function_definition
  (function_identifier (lowercase_identifier) @name)) @definition.function

(struct_constructor_declaration
  (lowercase_identifier) @name) @definition.function

(trait_method_declaration
  (function_identifier (lowercase_identifier) @name)) @definition.function

(struct_definition
  (identifier) @name) @definition.struct

(tuple_struct_definition
  (identifier) @name) @definition.struct

(enum_definition
  (identifier) @name) @definition.enum

(type_definition
  (identifier) @name) @definition.type

(error_type_definition
  (identifier) @name) @definition.type

(trait_definition
  (identifier) @name) @definition.interface

(const_definition
  (uppercase_identifier) @name) @definition.constant
