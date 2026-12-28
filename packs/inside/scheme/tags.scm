; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
(list
  .
  (symbol) @_define
  .
  (list
    .
    [
      (symbol) @name
      
      (list . (symbol) @name)
      (list . (list . [(symbol) (list)] @name))
    ])
  (#eq? @_define "define")) @definition.function

(list
  .
  (symbol) @_define
  .
  (symbol) @name
  (#eq? @_define "define")) @definition.constant
