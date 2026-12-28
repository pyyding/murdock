; Murdock's declarations for make: variables, without what is only added to one, `define`s and targets.
(variable_assignment . name: (word) @name ["=" ":=" "::=" "?=" "!="]) @def.constant
(define_directive name: (word) @name) @def.macro
; A pattern, a file with an ending and `.PHONY` are no names.
((rule (targets (word) @name)) @def.function (#match? @name "^[A-Za-z0-9_-]+$"))
