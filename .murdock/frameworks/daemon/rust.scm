; ("GET", "/v1/machine") => …
(match_arm
  pattern: (match_pattern
    (tuple_pattern . (string_literal) @verb . (string_literal) @path))) @door.route

; "/v1/act" => run(…) is sent, every other arm is read
(match_arm
  pattern: (match_pattern . (string_literal) @path (#match? @path "^\"/v1/") !condition)
  value: (call_expression function: (identifier) @_f (#eq? @_f "run"))
  (#set! verb "POST")) @door.route

(match_arm
  pattern: (match_pattern . (string_literal) @path (#match? @path "^\"/v1/") !condition)
  value: [
    (call_expression function: (scoped_identifier))
    (block)
  ]
  (#set! verb "GET")) @door.route

; if path == "/v1/home" { … }
(if_expression
  condition: (binary_expression
    left: (identifier) @_p (#eq? @_p "path")
    right: (string_literal) @path (#not-any-of? @path "\"/v1/report\"" "\"/v1/viewed\"" "\"/v1/review/add\""))
  (#set! verb "GET")) @door.route

(if_expression
  condition: (binary_expression
    left: (identifier) @_p (#eq? @_p "path")
    right: (string_literal) @path (#any-of? @path "\"/v1/report\"" "\"/v1/viewed\"" "\"/v1/review/add\""))
  (#set! verb "POST")) @door.route

(if_expression
  condition: (binary_expression right: (identifier) @_p (#eq? @_p "PICTURE"))
  (#set! verb "GET") (#set! path "/v1/picture")) @door.route

; The last arm of each match is the one route left.
(match_arm
  pattern: (match_pattern "_")
  value: (call_expression
    function: (identifier) @_f (#eq? @_f "run")
    arguments: (arguments (closure_expression
      parameters: (closure_parameters (parameter
        type: (scoped_type_identifier name: (type_identifier) @_t (#eq? @_t "CommentRequest")))))))
  (#set! verb "POST") (#set! path "/v1/comment")) @door.route

(match_arm
  pattern: (match_pattern "_")
  value: (call_expression
    arguments: (arguments (reference_expression (try_expression (call_expression
      function: (scoped_identifier name: (identifier) @_f (#eq? @_f "build_log")))))))
  (#set! verb "GET") (#set! path "/v1/build/log")) @door.route

(function_item name: (identifier) @name (#eq? @name "handle")) @door.daemon
