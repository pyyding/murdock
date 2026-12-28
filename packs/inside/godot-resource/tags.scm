; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
(section
  (identifier) @_type
  (attribute
    (identifier) @_attr_type
    (string) @name)
  (#eq? @_type "node")
  (#eq? @_attr_type "name")) @definition.struct

(section
  (identifier) @name
  (#not-eq? @name "node")) @definition.struct
