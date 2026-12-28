(export_statement "default"
  declaration: (function_declaration
    name: (identifier) @name (#not-any-of? @name "Root" "Layout" "Tabs"))) @door.phone-screen

; export default apart(Write)
(export_statement "default"
  value: (call_expression arguments: (arguments . (identifier) @path))) @door.phone-screen
