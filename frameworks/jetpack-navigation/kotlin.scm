; Jetpack navigation front doors, for `murdock intel entrypoints` (docs/code-intelligence.md §12).
; A destination is registered by a call whose lambda renders the screen: its span is the door.

; entry<BookmarksNavKey> { … } / composable<TopicRoute> { … } / dialog<…> { … }
(call_expression
  (simple_identifier) @verb (#match? @verb "^(entry|composable|dialog|navigation|bottomSheet)$")
  (call_suffix
    (type_arguments (type_projection (user_type (type_identifier) @path))))) @door.screen

; composable("route") { … }
(call_expression
  (simple_identifier) @verb (#match? @verb "^(composable|dialog|navigation|bottomSheet)$")
  (call_suffix
    (value_arguments . (value_argument (string_literal) @path)))) @door.screen
