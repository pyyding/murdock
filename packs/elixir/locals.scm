; Scopes and the locals declared in them (`intel::facts`), with a local's written type where
; one is written.

; A function knows nothing of the variables around it.
(call
  target: (identifier) @_def
  (#any-of? @_def "def" "defp" "defmacro" "defmacrop" "test")) @local.scope.closed

(call
  target: (identifier) @_for
  (#any-of? @_for "for" "with")) @local.scope

[
  (source)
  (stab_clause)
  (do_block)
] @local.scope

; What a function takes, with a guard behind it or without: `def go(%{id: id} = it) when id > 0`.
(call
  target: (identifier) @_def
  (arguments
    .
    [
      (call (arguments) @local.pattern)
      (binary_operator left: (call (arguments) @local.pattern))
    ])
  (#any-of? @_def "def" "defp" "defmacro" "defmacrop"))

(call
  target: (identifier) @_def
  (arguments (string) . (_) @local.pattern)
  (#eq? @_def "test"))

(stab_clause
  left: (_) @local.pattern)

(binary_operator
  left: (_) @local.pattern
  operator: ["=" "<-"])

; In a pattern, and bound outside it: `^id`, the size in `<<a::size>>`, a default, a guard, what is called.
(unary_operator
  operator: "^") @local.apart

(binary_operator
  operator: ["::" "\\\\" "when"]
  right: (_) @local.apart)

(call
  target: (_) @local.apart)

; A name that is one of something else, whatever variable is called the same.
[
  (keyword)
  (atom)
] @part

(call
  target: (identifier) @part)
