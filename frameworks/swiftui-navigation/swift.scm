; SwiftUI front doors, for `murdock intel entrypoints` (docs/code-intelligence.md §12).
; A router is a switch over the destination a navigationDestination, sheet or tab closure is
; handed; each case renders a screen, and its span is the door.
(switch_statement
  expr: (simple_identifier) @_v (#match? @_v "^(destination|route|sheet|tab|screen|path)$")
  (switch_entry
    (switch_pattern (pattern (simple_identifier) @path))) @door.screen)
