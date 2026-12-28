(binary_operator
    lhs: (identifier) @name
    operator: "<-"
    rhs: (function_definition)
) @definition.function

(binary_operator
    lhs: (identifier) @name
    operator: "="
    rhs: (function_definition)
) @definition.function

(binary_operator
    lhs: (string) @name
    operator: "<-"
    rhs: (function_definition)
) @definition.function

(binary_operator
    lhs: (string) @name
    operator: "="
    rhs: (function_definition)
) @definition.function

(call
    function: (identifier) @name
) @reference.call

(call
    function: (namespace_operator
        rhs: (identifier) @name
    )
) @reference.call

; Murdock's: a name in quotes, what a file holds, and classes.
(binary_operator lhs: (string content: (string_content) @name) operator: ["<-" "="] rhs: (function_definition)) @def.function
(program (binary_operator lhs: (identifier) @name operator: ["<-" "=" "<<-"]) @def.constant)
((call function: (identifier) @makes arguments: (arguments . argument: (argument value: (string content: (string_content) @name)))) @def.class
  (#any-of? @makes "setClass" "setRefClass"))
((call function: (identifier) @makes arguments: (arguments . argument: (argument value: (string content: (string_content) @name)))) @def.function
  (#eq? @makes "setGeneric"))
; `R6Class("Box", public = list(size = 1, area = function() 1))`
((call function: [(identifier) @makes (namespace_operator rhs: (identifier) @makes)]
  arguments: (arguments argument: (argument value: (call arguments: (arguments argument: (argument name: (identifier) @name) @def.field)))))
  (#eq? @makes "R6Class"))
((call function: [(identifier) @makes (namespace_operator rhs: (identifier) @makes)]
  arguments: (arguments argument: (argument value: (call arguments: (arguments argument: (argument name: (identifier) @name value: (function_definition)) @def.function)))))
  (#eq? @makes "R6Class"))
