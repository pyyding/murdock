; Scopes and the locals declared in them (`intel::facts`), with a local's written type and the
; value it starts as.

[
  (method_declaration)
  (constructor_declaration)
  (operator_declaration)
  (indexer_declaration)
  (accessor_declaration)
  (local_function_statement)
  (lambda_expression)
  (anonymous_method_expression)
  (for_statement)
  (foreach_statement)
  (using_statement)
  (catch_clause)
  (switch_section)
  (switch_expression_arm)
  (block)
  (query_expression)
] @local.scope

(parameter
  type: (_)? @local.type
  name: (identifier) @local.definition)

; `params int[] rest` stands in the list itself.
(parameter_list
  type: (_) @local.type
  name: (identifier) @local.definition)

(implicit_parameter) @local.definition

(local_declaration_statement
  (variable_declaration
    type: (_) @local.type
    (variable_declarator
      name: (identifier) @local.definition
      (_)? @local.value)))

(using_statement
  (variable_declaration
    type: (_) @local.type
    (variable_declarator
      name: (identifier) @local.definition
      (_)? @local.value)))

(for_statement
  initializer: (variable_declaration
    type: (_) @local.type
    (variable_declarator
      name: (identifier) @local.definition
      (_)? @local.value)))

(foreach_statement
  type: (_) @local.type
  left: (identifier) @local.definition)

(tuple_pattern
  name: (identifier) @local.definition)

(catch_declaration
  type: (_) @local.type
  name: (identifier) @local.definition)

(declaration_pattern
  type: (_) @local.type
  name: (identifier) @local.definition)

(recursive_pattern
  type: (_) @local.type
  name: (identifier) @local.definition)

(declaration_expression
  type: (_) @local.type
  name: (identifier) @local.definition)

; What a method returns, and what a type holds.
(method_declaration
  returns: (_) @gives
  name: (identifier) @gives.of)

(class_declaration
  name: (identifier) @holder
  body: (declaration_list
    [
      (property_declaration
        type: (_) @held
        name: (identifier) @held.name)
      (field_declaration
        (variable_declaration
          type: (_) @held
          (variable_declarator name: (identifier) @held.name)))
    ]))

; `from r in rows let t = r.Total join o in all on t equals o.Id into g select g`
(from_clause
  name: (identifier) @local.definition)

(let_clause
  .
  (identifier) @local.definition)

(join_clause
  .
  (identifier) @local.definition)

(join_into_clause
  (identifier) @local.definition)

(query_expression
  (identifier) @local.definition)

; A name that is one of something else, whatever variable is called the same.
(initializer_expression
  (assignment_expression
    left: (identifier) @part))

(_ type: (identifier) @part)

(method_declaration returns: (identifier) @part)

(generic_name . (identifier) @part)

(type_argument_list (identifier) @part)

(base_list (identifier) @part)
