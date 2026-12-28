; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
((xhtml_tag) @injection.content
 (#set! injection.combined)
 (#set! injection.include-children)
 (#set! injection.language "html"))

((block_quote
   !language
   (quote_content) @injection.content)
  (#set! injection.language "erlang"))

(block_quote
  language: (language_identifier) @injection.language
  (quote_content) @injection.content)

((macro
   (tag) @_tag
   (argument) @injection.content)
 (#eq? @_tag "@type")
 (#set! injection.language "erlang")
 (#set! injection.include-children))
