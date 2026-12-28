; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
(
  (comment)* @doc
  .
  [
    (function_definition
      [(function_rule name: (_) @name) @definition.function
       (function_fact name: (_) @name) @definition.function])
    (predicate_definition
      [(predicate_rule name: (_) @name) @definition.function
       (predicate_fact name: (_) @name) @definition.function])
    (actor_definition
      [(action_rule name: (_) @name) @definition.function
       (nonbacktrackable_predicate_rule name: (_) @name) @definition.function])
  ]
  (#strip! @doc "^%\\s*")
  (#select-adjacent! @doc @definition.function)
)

(module_declaration (_) @name) @definition.module
