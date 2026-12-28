; Murdock's declarations for Elixir.
((call target: (identifier) @is (arguments . (alias) @name)) @def.module (#any-of? @is "defmodule" "defprotocol"))
; Every clause of a function: the first of a run of them declares it.
((do_block (call target: (identifier) @is (arguments . [(identifier) @name (call target: (identifier) @name) (binary_operator left: [(identifier) @name (call target: (identifier) @name)] operator: "when")])) @def.clause)
  (#any-of? @is "def" "defp" "defdelegate" "defguard" "defguardp" "defmacro" "defmacrop" "defn" "defnp"))
; `@type id :: integer`, `@callback area(t) :: integer`, and a module's constants.
((unary_operator operator: "@" operand: (call target: (identifier) @is (arguments (binary_operator left: [(identifier) @name (call target: (identifier) @name)])))) @def.type
  (#any-of? @is "type" "typep" "opaque"))
((unary_operator operator: "@" operand: (call target: (identifier) @is (arguments (binary_operator left: [(identifier) @name (call target: (identifier) @name)])))) @def.function
  (#any-of? @is "callback" "macrocallback"))
((do_block (unary_operator operator: "@" operand: (call target: (identifier) @name (arguments))) @def.constant)
  (#not-any-of? @name "after_compile" "before_compile" "behaviour" "callback" "compile" "deprecated" "derive" "describetag" "dialyzer" "doc"
    "enforce_keys" "external_resource" "impl" "macrocallback" "moduledoc" "moduletag" "on_definition" "on_load" "opaque" "optional_callbacks" "since" "spec"
    "tag" "type" "typedoc" "typep"))
