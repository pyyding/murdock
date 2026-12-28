; NestJS front doors, for `murdock intel entrypoints` (docs/code-intelligence.md §12).
; A member's decorators are its siblings in the class body, before it; a class's are children.

; REST: @Get(':id') / @Post() … inside a @Controller('prefix').
(class_body
  (decorator
    (call_expression
      function: (identifier) @verb (#match? @verb "^(Get|Post|Put|Patch|Delete|All|Options|Head)$")
      arguments: (arguments . (string)? @path)))
  .
  (decorator)*
  .
  (method_definition name: (property_identifier) @name) @door.route)

(class_declaration
  decorator: (decorator
    (call_expression
      function: (identifier) @_c (#eq? @_c "Controller")
      arguments: (arguments . (string) @prefix.path)))) @prefix

; GraphQL: @Query() / @Mutation() / @Subscription() / @ResolveField(), named by the method
; unless the options say { name: '…' }.
(class_body
  (decorator
    (call_expression
      function: (identifier) @verb (#match? @verb "^(Query|Mutation|Subscription|ResolveField)$")
      arguments: (arguments
        (object
          (pair key: (property_identifier) @_n (#eq? @_n "name") value: (string) @path))?)))
  .
  (decorator)*
  .
  (method_definition name: (property_identifier) @name) @door.graphql)

; Jobs and handlers.
(class_body
  (decorator
    (call_expression
      function: (identifier) @_j (#match? @_j "^(Cron|Interval|Timeout|Process)$")))
  .
  (decorator)*
  .
  (method_definition name: (property_identifier) @name) @door.job)

(class_body
  (decorator
    (call_expression
      function: (identifier) @_l (#match? @_l "^(OnEvent|EventPattern|MessagePattern|SubscribeMessage|OnQueueEvent)$")))
  .
  (decorator)*
  .
  (method_definition name: (property_identifier) @name) @door.listener)

; `export class` carries its decorators on the export statement.
(export_statement
  decorator: (decorator
    (call_expression
      function: (identifier) @_c (#eq? @_c "Controller")
      arguments: (arguments . (string) @prefix.path)))
  declaration: (class_declaration)) @prefix

; @Controller(['accounts', 'account']): the first path is the current one.
(export_statement
  decorator: (decorator
    (call_expression
      function: (identifier) @_c (#eq? @_c "Controller")
      arguments: (arguments . (array . (string) @prefix.path))))
  declaration: (class_declaration)) @prefix
