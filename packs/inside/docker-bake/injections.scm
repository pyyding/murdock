; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
((comment) @injection.content
  (#set! injection.language "comment"))

; https://docs.docker.com/build/bake/reference/#targetdockerfile-inline
(block
  (identifier) @_target (#eq? @_target "target")
  (body
    (attribute
      (identifier) @_attr (#eq? @_attr "dockerfile-inline")
      (expression
        (template_expr
          (heredoc_template
            (template_literal) @injection.content)))))
  (#set! injection.language "dockerfile"))

(function_call
  (identifier) @_name (#eq? @_name "regex")
  (function_arguments
    (expression
      (literal_value
        (string_lit
          (template_literal) @injection.content))))
  (#set! injection.language "regex"))
