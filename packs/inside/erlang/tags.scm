; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
((attribute
  name: (atom) @_attr
  (arguments (atom) @name)) @definition.module
 (#eq? @_attr "module"))

((attribute
    name: (atom) @_attr
    (arguments . (atom) @name)) @definition.constant
 (#eq? @_attr "define"))

((attribute
    name: (atom) @_attr
    (arguments . (call function: [(variable) (atom)] @name))) @definition.macro
 (#eq? @_attr "define"))

((attribute
   name: (atom) @_attr
   (arguments
     .
     (atom) @name)) @definition.struct
 (#eq? @_attr "record"))

((attribute
  name: (atom) @_attr
  (arguments
    .
    [(atom) (macro)] 
    [
      
      (tuple (atom)? @name)
      
      (tuple
        (binary_operator
          left: (atom) @name
          operator: ["=" "::"]))
      
      (tuple
        (binary_operator
          left:
            (binary_operator
              left: (atom) @name
              operator: "=")
          operator: "::"))
    ])) @definition.field
 (#eq? @_attr "record"))

((attribute
    name: (atom) @_attr
    (stab_clause name: (atom) @name)) @definition.interface
 (#any-of? @_attr "spec" "callback"))

((attribute
    name: (atom) @_attr
    (arguments
      (binary_operator
        left: [
          (atom) @name
          (call function: (atom) @name)
        ]
        operator: "::"))) @definition.type
 (#any-of? @_attr "type" "opaque"))

(function_clause name: (atom) @name) @definition.function
