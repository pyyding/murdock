; Scopes and the locals declared in them (`intel::facts`), with a local's written type and the
; value it starts as.

[
  (function_item)
  (closure_expression)
  (block)
  (match_arm)
  (while_expression)
  (for_expression)
] @local.scope

; What `if let` binds is not there in its `else`.
(if_expression
  consequence: (_) @local.scope.end) @local.scope

(let_declaration
  pattern: (identifier) @local.definition
  type: (_)? @local.type
  value: (_)? @local.value)

(parameter
  pattern: (identifier) @local.definition
  type: (_) @local.type)

(closure_parameters
  (identifier) @local.definition) @local.given

; What a function hands to the function it is given: `f: impl FnOnce(&mut Heard) -> T`, `&dyn Fn(&Row)`,
; `Box<dyn Fn(&Row)>`, `fn(&Row)`, or `f: F` with `F: Fn(&Row)` in either place.
(function_item
  name: (identifier) @takes.of
  parameters: (parameters
    (parameter type: [
      (function_type parameters: (parameters (_) @takes))
      (abstract_type trait: (function_type parameters: (parameters (_) @takes)))
      (reference_type type: (dynamic_type trait: (function_type parameters: (parameters (_) @takes))))
      (reference_type type: (abstract_type trait: (function_type parameters: (parameters (_) @takes))))
      (generic_type type_arguments: (type_arguments
        (dynamic_type trait: (function_type parameters: (parameters (_) @takes)))))
    ]) @takes.at))

(function_item
  name: (identifier) @takes.of
  type_parameters: (type_parameters
    (type_parameter
      name: (type_identifier) @_by
      bounds: (trait_bounds (function_type parameters: (parameters (_) @takes)))))
  parameters: (parameters (parameter type: (type_identifier) @_is) @takes.at)
  (#eq? @_by @_is))

(function_item
  name: (identifier) @takes.of
  parameters: (parameters (parameter type: (type_identifier) @_is) @takes.at)
  (where_clause
    (where_predicate
      left: (type_identifier) @_by
      bounds: (trait_bounds (function_type parameters: (parameters (_) @takes)))))
  (#eq? @_by @_is))

; What an `if`, a `match` or a block may be, and what no value comes out of.
(block (_) @branch .) @either
(if_expression consequence: (_) @branch) @either
(if_expression alternative: (else_clause (_) @branch)) @either
(match_expression
  body: (match_block (match_arm value: (_) @branch))) @either

[
  (return_expression)
  (break_expression)
  (continue_expression)
  (expression_statement [(return_expression) (break_expression) (continue_expression)])
] @never

((macro_invocation macro: (identifier) @_m) @never
  (#any-of? @_m "panic" "unreachable" "todo" "unimplemented" "bail"))
((expression_statement (macro_invocation macro: (identifier) @_m)) @never
  (#any-of? @_m "panic" "unreachable" "todo" "unimplemented" "bail"))

; What a pattern takes out of something: `Run::Fold(plan, _)`, `Held { plan, how: ref it }`. A
; capitalised name standing alone is a constant or a variant, not a local.
(tuple_struct_pattern
  type: (_) @local.of
  [
    (identifier) @local.part
    (ref_pattern (identifier) @local.part)
    (mut_pattern (identifier) @local.part)
    (reference_pattern (identifier) @local.part)
  ]
  (#not-match? @local.part "^[A-Z]")) @local.parts

(struct_pattern
  type: (_) @local.of
  (field_pattern
    name: (shorthand_field_identifier) @local.part @local.slot))

(struct_pattern
  type: (_) @local.of
  (field_pattern
    name: (field_identifier) @local.slot
    pattern: [
      (identifier) @local.part
      (ref_pattern (identifier) @local.part)
      (mut_pattern (identifier) @local.part)
      (reference_pattern (identifier) @local.part)
    ])
  (#not-match? @local.part "^[A-Z]"))

([
  (tuple_pattern (identifier) @local.part)
  (tuple_pattern (mut_pattern (identifier) @local.part))
  (tuple_pattern (ref_pattern (identifier) @local.part))
  (slice_pattern (identifier) @local.part)
  (captured_pattern . (identifier) @local.part)
  (for_expression pattern: (identifier) @local.part)
  (match_pattern . (identifier) @local.part)
]
  (#not-match? @local.part "^[A-Z]"))

(enum_variant
  name: (identifier) @holder
  body: (ordered_field_declaration_list type: (_) @held))

(enum_variant
  name: (identifier) @holder
  body: (field_declaration_list
    (field_declaration
      name: (field_identifier) @held.name
      type: (_) @held)))

(struct_item
  name: (type_identifier) @holder
  body: (ordered_field_declaration_list type: (_) @held))

(struct_item
  name: (type_identifier) @holder
  body: (field_declaration_list
    (field_declaration
      name: (field_identifier) @held.name
      type: (_) @held)))

; What a function returns, and what takes the one value out of it: `x?`, `x.unwrap()`,
; `match x { Ok(y) => y, … }`, `let Some(y) = x`.
(function_item
  name: (identifier) @gives.of
  return_type: (_) @gives)

(function_signature_item
  name: (identifier) @gives.of
  return_type: (_) @gives)

(try_expression (_) @opened) @open

(call_expression
  function: (field_expression
    value: (_) @opened
    field: (field_identifier) @_m)
  (#any-of? @_m "unwrap" "expect" "unwrap_or_default" "unwrap_or_else" "unwrap_or")) @open

(call_expression
  function: (field_expression
    value: (_) @kept
    field: (field_identifier) @_m)
  (#any-of? @_m "context" "with_context" "map_err" "ok" "ok_or" "ok_or_else" "as_ref" "as_mut")) @open

(match_expression
  value: (_) @opened
  body: (match_block
    (match_arm
      pattern: (match_pattern
        (tuple_struct_pattern
          type: (identifier) @_o
          (identifier) @_in))
      value: (identifier) @_out))
  (#any-of? @_o "Some" "Ok")
  (#eq? @_in @_out)) @open

([
  (let_declaration
    pattern: (tuple_struct_pattern
      type: (identifier) @_o
      [(identifier) @local.definition (mut_pattern (identifier) @local.definition)])
    value: (_) @local.opened)
  (let_condition
    pattern: (tuple_struct_pattern
      type: (identifier) @_o
      [(identifier) @local.definition (mut_pattern (identifier) @local.definition)])
    value: (_) @local.opened)
]
  (#any-of? @_o "Some" "Ok"))

(match_expression
  value: (_) @local.opened
  body: (match_block
    (match_arm
      pattern: (match_pattern
        (tuple_struct_pattern
          type: (identifier) @_o
          (identifier) @local.definition))))
  (#any-of? @_o "Some" "Ok"))
