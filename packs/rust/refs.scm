; What each reference does (`intel::facts`): calls, constructions, writes, names handed to a
; call, member reads.

(call_expression
  function: (identifier) @name
  arguments: (arguments) @arguments) @call

(call_expression
  function: (field_expression
    value: (_) @receiver
    field: (field_identifier) @name)
  arguments: (arguments) @arguments) @call

(call_expression
  function: (scoped_identifier
    path: (_) @path
    name: (identifier) @name)
  arguments: (arguments) @arguments) @call

(struct_expression
  name: (type_identifier) @name) @construct

(assignment_expression
  left: (field_expression
    value: (_) @receiver
    field: (field_identifier) @name)
  right: (_) @value) @write

(assignment_expression
  left: (identifier) @name
  right: (_) @value) @write

(arguments
  (identifier) @pass)

(arguments
  (field_expression
    value: (_) @receiver
    field: (field_identifier) @name) @pass)

(arguments
  (scoped_identifier
    path: (_) @path
    name: (identifier) @name) @pass)

(field_expression
  value: (_) @receiver
  field: (field_identifier) @name) @read

(type_identifier) @type

; The object the code runs on; expressions that are what they hold; arguments that stand for any
; number; and what belongs to its type rather than to each object made.

(self) @own

[
  (try_expression (_) @wrapped)
  (await_expression (_) @wrapped)
  (parenthesized_expression (_) @wrapped)
] @wrapper

(call_expression
  function: (field_expression
    value: (_) @wrapped
    field: (field_identifier) @_m)
  (#eq? @_m "clone")) @wrapper

; What a macro is given: `println!("{}", told(a))`.
(macro_invocation (token_tree) @loose)

; What only a test build has: under `#[test]` (or `#[tokio::test]`), `#[cfg(test)]` or
; `#[cfg(all(test, …))]`, past other attributes and comments.
((attribute_item (attribute [
    (identifier) @_test
    (scoped_identifier name: (identifier) @_test)] (#eq? @_test "test")))
  . [(attribute_item) (line_comment) (block_comment)]*
  . (function_item) @test)

((attribute_item (attribute
    (identifier) @_cfg (#eq? @_cfg "cfg")
    arguments: (token_tree) @_when
    (#match? @_when "^\\(\\s*(test\\s*,?|all\\s*\\((.*[,(])?\\s*test\\s*[,)].*)\\s*\\)$")
    (#not-match? @_when "\\b(not|any)\\s*\\([^()]*\\btest\\b")))
  . [(attribute_item) (line_comment) (block_comment)]*
  . [
    (mod_item) (function_item) (impl_item) (struct_item) (enum_item) (union_item) (trait_item)
    (type_item) (const_item) (static_item) (use_declaration) (macro_definition)
  ] @test)
