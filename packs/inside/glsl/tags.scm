; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
(function_declarator
  declarator: [(identifier) (field_identifier)] @name) @definition.function

(preproc_function_def name: (identifier) @name) @definition.function

(preproc_def name: (identifier) @name) @definition.constant

(type_definition
  declarator: (type_identifier) @name) @definition.type

(struct_specifier
  name: (type_identifier) @name) @definition.struct

(enum_specifier
  name: (type_identifier) @name) @definition.enum

(union_specifier
  name: (type_identifier) @name) @definition.struct
