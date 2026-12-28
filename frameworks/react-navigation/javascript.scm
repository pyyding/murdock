; React Navigation front doors, for `murdock intel entrypoints` (docs/code-intelligence.md §12).
; <Stack.Screen name="Profile" component={ProfileScreen} /> or getComponent={() => …}: the
; element's span is the door, so the component named inside it reaches it.
(jsx_self_closing_element
  name: (member_expression property: (property_identifier) @_s (#eq? @_s "Screen"))
  (jsx_attribute (property_identifier) @_n (#eq? @_n "name") (string) @path)) @door.screen

(jsx_opening_element
  name: (member_expression property: (property_identifier) @_s (#eq? @_s "Screen"))
  (jsx_attribute (property_identifier) @_n (#eq? @_n "name") (string) @path)) @door.screen
