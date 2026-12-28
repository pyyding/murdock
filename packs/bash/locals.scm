; Scopes and the locals declared in them (`intel::facts`), with a local's written type where
; one is written.

; The whole file too: a variable is read with a `$` that its declaration has not.
[
  (program)
  (function_definition)
] @local.scope

(variable_assignment
  name: (variable_name) @local.definition)

(declaration_command
  (variable_name) @local.definition)

(for_statement
  variable: (variable_name) @local.definition)

(command
  name: (command_name (word) @_read)
  argument: (word) @local.definition
  (#eq? @_read "read")
  (#match? @local.definition "^[A-Za-z_]"))

; A plain word is a command or a text; a variable has its `$`.
(word) @part
