[
  "@at-root"
  "@debug"
  "@error"
  "@extend"
  "@forward"
  "@mixin"
  "@use"
  "@warn"
] @keyword

"@function" @keyword.function

"@return" @keyword.return

"@include" @keyword.import

[
  "@while"
  "@each"
  "@for"
  "from"
  "through"
  "in"
] @keyword.repeat

(js_comment) @comment @spell

(function_name) @function

[
  ">="
  "<="
] @operator

(mixin_statement
  name: (identifier) @function)

(mixin_statement
  (parameters
    (parameter) @variable.parameter))

(function_statement
  name: (identifier) @function)

(function_statement
  (parameters
    (parameter) @variable.parameter))

(plain_value) @string

(keyword_query) @function

(identifier) @variable

(variable) @variable

(argument) @variable.parameter

(arguments
  (variable) @variable.parameter)

[
  "["
  "]"
] @punctuation.bracket

(include_statement
  (identifier) @function)


(comment) @comment
(property_name) @property
(feature_name) @property
(attribute_name) @attribute
(tag_name) @tag
(class_name) @type
(id_name) @type
(keyframes_name) @type
(namespace_name) @type
(nesting_selector) @type
(placeholder) @type
(color_value) @constant
(string_value) @string
(integer_value) @number
(float_value) @number
(unit) @number
(important) @keyword
(at_keyword) @keyword
["," ":" ";" "." "#" "{" "}" "(" ")"] @punctuation
["*" "+" "-" "/" "="] @operator
