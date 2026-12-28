; useRead('/v1/home'), useWrite('/v1/act'), useRead(`/v1/plan${…}`), ask(fetch, at, '/v1/pair')
(call_expression
  function: [(identifier) @_f (await_expression (identifier) @_f)]
  (#any-of? @_f "useRead" "useWrite" "useWriteHere" "ask")
  arguments: (arguments [(string) (template_string)] @path (#match? @path "^.?/v1/"))) @client.route

; useRead(on ? `/v1/find${…}` : null)
(call_expression
  function: (identifier) @_f (#eq? @_f "useRead")
  arguments: (arguments . (ternary_expression
    consequence: [(string) (template_string)] @path))) @client.route

; const path = `/v1/plan${…}`
(variable_declarator
  value: (template_string) @path (#match? @path "^`/v1/[a-z/]+[$]")) @client.route

; useRead(about('change', target)), also behind a question, and `const path = about('build', …)`
(call_expression
  function: (identifier) @_f (#eq? @_f "useRead")
  arguments: (arguments . (call_expression
    function: (identifier) @_a (#eq? @_a "about")
    arguments: (arguments . (string) @path)))) @client.route

(call_expression
  function: (identifier) @_f (#eq? @_f "useRead")
  arguments: (arguments . (ternary_expression
    consequence: (call_expression
      function: (identifier) @_a (#eq? @_a "about")
      arguments: (arguments . (string) @path))))) @client.route

(variable_declarator
  name: (identifier) @_n (#eq? @_n "path")
  value: (call_expression
    function: (identifier) @_a (#eq? @_a "about")
    arguments: (arguments . (string) @path))) @client.route

; picture(): request(m, about('picture', …))
(call_expression
  function: (identifier) @_f (#eq? @_f "request")
  arguments: (arguments (call_expression
    function: (identifier) @_a (#eq? @_a "about")
    arguments: (arguments . (string) @path)))) @client.route
