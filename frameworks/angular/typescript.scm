; Angular front doors, for `murdock intel entrypoints` (docs/code-intelligence.md §12).
; A page is a route definition: `{ path, component | loadComponent | loadChildren }`, its span
; the door. A component's methods are called from its template, so a component (@component)
; is climbed to, and from there to the route, dialog or parent that renders it.

(object
  (pair key: (property_identifier) @_p (#eq? @_p "path") value: (_) @path)
  (pair key: (property_identifier) @_c (#match? @_c "^(component|loadComponent|loadChildren|redirectTo)$"))) @door.page

(object
  (pair key: (property_identifier) @_c (#match? @_c "^(component|loadComponent|loadChildren)$"))
  (pair key: (property_identifier) @_p (#eq? @_p "path") value: (_) @path)) @door.page

; @Component({...}) export class X / class X
(export_statement
  decorator: (decorator (call_expression function: (identifier) @_d (#eq? @_d "Component")))
  declaration: (class_declaration name: (type_identifier) @name)) @component

(class_declaration
  decorator: (decorator (call_expression function: (identifier) @_d (#eq? @_d "Component")))
  name: (type_identifier) @name) @component

; bootstrapApplication(AppComponent): the shell every page sits in — what a global dialog,
; header or toast is reached through.
(call_expression
  function: (identifier) @_b (#eq? @_b "bootstrapApplication")
  arguments: (arguments . (identifier) @path)) @door.app
