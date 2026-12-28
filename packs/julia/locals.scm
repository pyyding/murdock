; Scopes and the locals declared in them (`intel::facts`), with a local's written type where
; one is written.

[
  (function_definition)
  (macro_definition)
  (arrow_function_expression)
  (do_clause)
  (for_statement)
  (while_statement)
  (let_statement)
  (comprehension_expression)
  (generator)
  (catch_clause)
] @local.scope

; `half(x) = x / 2`
(assignment
  .
  [
    (call_expression)
    (where_expression)
    (typed_expression (call_expression))
  ]) @local.scope

; What a function takes: in its signature alone, as a call's arguments look the same.
(signature
  [
    (call_expression (argument_list
      [
        (identifier) @local.definition
        (typed_expression . (identifier) @local.definition . (_) @local.type)
        (splat_expression (identifier) @local.definition)
        (assignment . (identifier) @local.definition)
        (assignment . (typed_expression . (identifier) @local.definition . (_) @local.type))
      ]))
    (where_expression (call_expression (argument_list
      [
        (identifier) @local.definition
        (typed_expression . (identifier) @local.definition . (_) @local.type)
        (splat_expression (identifier) @local.definition)
        (assignment . (identifier) @local.definition)
        (assignment . (typed_expression . (identifier) @local.definition . (_) @local.type))
      ])))
    (typed_expression (call_expression (argument_list
      [
        (identifier) @local.definition
        (typed_expression . (identifier) @local.definition . (_) @local.type)
        (splat_expression (identifier) @local.definition)
        (assignment . (identifier) @local.definition)
        (assignment . (typed_expression . (identifier) @local.definition . (_) @local.type))
      ])))
    (where_expression (typed_expression (call_expression (argument_list
      [
        (identifier) @local.definition
        (typed_expression . (identifier) @local.definition . (_) @local.type)
        (splat_expression (identifier) @local.definition)
        (assignment . (identifier) @local.definition)
        (assignment . (typed_expression . (identifier) @local.definition . (_) @local.type))
      ]))))
    (argument_list
      [
        (identifier) @local.definition
        (typed_expression . (identifier) @local.definition . (_) @local.type)
        (splat_expression (identifier) @local.definition)
        (assignment . (identifier) @local.definition)
        (assignment . (typed_expression . (identifier) @local.definition . (_) @local.type))
      ])
  ])

(assignment
  .
  [
    (call_expression (argument_list
      [
        (identifier) @local.definition
        (typed_expression . (identifier) @local.definition . (_) @local.type)
        (splat_expression (identifier) @local.definition)
        (assignment . (identifier) @local.definition)
        (assignment . (typed_expression . (identifier) @local.definition . (_) @local.type))
      ]))
    (where_expression (call_expression (argument_list
      [
        (identifier) @local.definition
        (typed_expression . (identifier) @local.definition . (_) @local.type)
        (splat_expression (identifier) @local.definition)
        (assignment . (identifier) @local.definition)
        (assignment . (typed_expression . (identifier) @local.definition . (_) @local.type))
      ])))
    (typed_expression (call_expression (argument_list
      [
        (identifier) @local.definition
        (typed_expression . (identifier) @local.definition . (_) @local.type)
        (splat_expression (identifier) @local.definition)
        (assignment . (identifier) @local.definition)
        (assignment . (typed_expression . (identifier) @local.definition . (_) @local.type))
      ])))
  ])

(arrow_function_expression
  .
  (argument_list
    [
      (identifier) @local.definition
      (typed_expression . (identifier) @local.definition . (_) @local.type)
      (splat_expression (identifier) @local.definition)
      (assignment . (identifier) @local.definition)
      (assignment . (typed_expression . (identifier) @local.definition . (_) @local.type))
    ]))

(block
  (assignment
    .
    [
      (identifier) @local.definition
      (typed_expression . (identifier) @local.definition . (_) @local.type)
      (open_tuple (identifier) @local.definition)
      (tuple_expression (identifier) @local.definition)
    ]))

(let_statement
  (assignment . (identifier) @local.definition))

(local_statement
  [
    (identifier) @local.definition
    (assignment . (identifier) @local.definition)
  ])

(for_binding
  .
  [
    (identifier) @local.definition
    (tuple_expression (identifier) @local.definition)
  ])

(arrow_function_expression
  .
  (identifier) @local.definition)

(do_clause
  (identifier) @local.definition)

(catch_clause
  (identifier) @local.definition)

; `[x + y for x in xs, y in ys]` uses them before it names them.
(for_clause
  (for_binding
    .
    [
      (identifier) @local.definition
      (tuple_expression (identifier) @local.definition)
    ]) @local.everywhere)

; `@testset "…" begin … end` runs its block as a function of its own.
(macrocall_expression
  (macro_argument_list
    (compound_statement) @local.scope))

; A name that is one of something else, whatever variable is called the same.
(argument_list
  (assignment
    .
    (identifier) @part))
