; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
(alias
  alias_name: (identifier) @name) @definition.function

(assignment
  name: (identifier) @name) @definition.constant

(function
  name: (identifier) @name) @definition.function

(import
  (path) @name) @definition.module

(mod
  name: (identifier) @name) @definition.module

(recipe
  name: (identifier) @name) @definition.function

(unexport
  name: (identifier) @name) @definition.constant
