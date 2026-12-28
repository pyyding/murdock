; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
(
  (comment)* @doc
  .
  (function_declaration
    name: (identifier) @name) @definition.function
  (#strip! @doc "^//\\s*")
  (#select-adjacent! @doc @definition.function)
)

(
  (comment)* @doc
  .
  (method_declaration
    name: (field_identifier) @name) @definition.method
  (#strip! @doc "^//\\s*")
  (#select-adjacent! @doc @definition.method)
)

(const_spec
  name: (identifier) @name) @definition.constant

(type_spec
  name: (type_identifier) @name) @definition.type

(type_alias
  name: (type_identifier) @name) @definition.type

(component_declaration
  name: (component_identifier) @name) @definition.function

(css_declaration
  name: (css_identifier) @name) @definition.function

(script_declaration
  name: (script_identifier) @name) @definition.function
