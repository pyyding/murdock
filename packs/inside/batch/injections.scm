; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
((comment) @injection.content
  (#set! injection.language "comment"))

; e.g. `echo hello123 | findstr /R "[a-z]*[0-9][0-9][0-9]"`
(cmd
  (command_name) @_command
  (argument_list
    (string) @injection.content)
  (#eq? @_command "findstr")
  (#set! injection.language "regex"))
