; Scopes and the locals declared in them (`intel::facts`), with a local's written type where
; one is written.

; A function's own name stands outside: it is the scope's around it.
(function
  patterns: (patterns) @local.scope) @local.scope.end

(bind
  match: (match) @local.scope) @local.scope.end

[
  (lambda)
  (alternative)
  (do)
  (let_in)
  (list_comprehension)
] @local.scope

(patterns) @local.pattern

(bind
  pattern: (_) @local.pattern)

(alternative
  pattern: (_) @local.pattern)

(pattern_guard
  pattern: (_) @local.pattern)

; `[a + b | (a, b) <- pairs]` uses them before it names them.
(generator
  pattern: (_) @local.pattern) @local.everywhere

; `Foo {name = it}` binds `it`, `Foo {name}` the name itself.
(field_pattern
  field: (_) @local.apart
  pattern: (_))

; What `where` and `let` declare is known in all of the scope around them, also above.
(local_binds
  decl: [
    (function name: (variable) @local.definition)
    (bind name: (variable) @local.definition)
  ] @local.everywhere)

; A name that is one of something else, whatever variable is called the same.
(field_name
  (variable) @part)
