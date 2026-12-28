; Express front doors, for `murdock intel entrypoints` (docs/code-intelligence.md §12).
; Registered by a call: the door is the call's span, so a change inside an inline handler, or a
; mention of a named handler passed to it, reaches it. No @name.

; app.get('/path', …handlers) / router.post(…) / api.all(…)
(call_expression
  function: (member_expression
    object: (identifier) @_r (#match? @_r "^(app|router|api|server|[a-z]*[Rr]outer|[a-z]*[Aa]pp)$")
    property: (property_identifier) @verb (#match? @verb "^(get|post|put|patch|delete|all|options|head)$"))
  arguments: (arguments . [(string) (template_string)] @path . (_))) @door.route

; router.route('/path').get(…).post(…): the verb of the outermost call, the path of the route.
(call_expression
  function: (member_expression
    object: (call_expression
      function: (member_expression property: (property_identifier) @_route (#eq? @_route "route"))
      arguments: (arguments . (string) @path))
    property: (property_identifier) @verb (#match? @verb "^(get|post|put|patch|delete|all)$"))) @door.route

; socket.on('event', handler) — a client's message is a front door like a request.
(call_expression
  function: (member_expression
    object: (identifier) @_s (#match? @_s "^(socket|io)$")
    property: (property_identifier) @_on (#eq? @_on "on"))
  arguments: (arguments . (string) @path . (_))) @door.listener
