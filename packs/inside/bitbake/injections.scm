; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
((python_function_definition) @injection.content
  (#set! injection.language "python")
  (#set! injection.include-children))

((anonymous_python_function (block) @injection.content)
  (#set! injection.language "python")
  (#set! injection.include-children))

((inline_python) @injection.content
  (#set! injection.language "python")
  (#set! injection.include-children))

((function_definition) @injection.content
  (#set! injection.language "bash")
  (#set! injection.include-children))

((comment) @injection.content
  (#set! injection.language "comment"))
