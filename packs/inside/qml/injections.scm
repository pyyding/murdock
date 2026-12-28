; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
((comment) @injection.content
  (#set! injection.language "comment"))

([
    (empty_statement)
    (expression_statement)
    (function_declaration)
    (generator_function_declaration)
    (statement_block)
    (switch_statement)
    (try_statement)
    (variable_declaration)
    (with_statement)
  ] @injection.content
  (#set! injection.include-children)
  (#set! injection.language "javascript"))
