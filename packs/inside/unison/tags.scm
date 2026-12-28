; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
(term_definition
  name: (regular_identifier) @name) @definition.function

(type_declaration
  (type_kw)
  (type_constructor
    ((type_name (regular_identifier) @name)) @definition.type))

(ability_declaration
  (ability_name) @name _) @definition.type
