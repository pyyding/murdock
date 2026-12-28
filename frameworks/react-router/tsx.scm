; React Router 7 route modules (file-based, flatRoutes). A module's ways in are its exported
; loader / clientLoader / action / clientAction and its default-exported component.
; The route comes from the file's name (`[file_routes]` in framework.toml), not from the code.
(export_statement
  declaration: (function_declaration
    name: (identifier) @name
    (#match? @name "^(loader|clientLoader|action|clientAction)$"))) @door.route

(export_statement
  declaration: (lexical_declaration
    (variable_declarator
      name: (identifier) @name
      (#match? @name "^(loader|clientLoader|action|clientAction)$")))) @door.route

; export default function Foo() {…}
(export_statement
  "default"
  declaration: (function_declaration name: (identifier) @name)) @door.page

; export default Component;  — the door is the export: the component it names reaches it.
(export_statement
  "default"
  value: (identifier) @_component (#match? @_component "^[A-Z]")) @door.page
