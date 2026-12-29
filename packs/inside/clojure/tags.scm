; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
((list_lit
  (sym_lit) @_kw
  .
  (sym_lit) @name) @definition.function
 (#any-of? @_kw "defn" "defn-" "defmethod" "defmulti"))

((list_lit
  (sym_lit) @_kw
  .
  (sym_lit) @name) @definition.macro
 (#eq? @_kw "defmacro"))

((list_lit
  (sym_lit) @_kw
  .
  (sym_lit) @name) @definition.interface
 (#any-of? @_kw "defprotocol" "definterface"))

((list_lit
  (sym_lit) @_kw
  .
  (sym_lit) @name) @definition.struct
 (#any-of? @_kw "defrecord" "deftype" "defstruct"))

((list_lit
  (sym_lit) @_kw
  .
  (sym_lit) @name) @definition.module
 (#eq? @_kw "ns"))

((list_lit
  (sym_lit) @_kw
  .
  (sym_lit) @name) @definition.constant
 (#any-of? @_kw "def" "defonce"))
