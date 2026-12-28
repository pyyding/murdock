; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
(raw_blck
  (blob) @injection.shebang @injection.content)

(raw_blck
	lang: (ident) @injection.language
  (blob) @injection.content)

((comment)
	@injection.content
	(#set! injection.language "comment"))
