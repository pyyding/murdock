; A later pattern wins over an earlier one for the same node.

(identifier) @variable

; resource "aws_s3_bucket" "logs" { versioning { … } }
(block (identifier) @type)
(config_file (body (block (identifier) @keyword)))
(attribute (identifier) @property)
(object_elem key: (expression (variable_expr (identifier) @property)))
(get_attr (identifier) @property)
(function_call (identifier) @function)

[ "for" "in" "if" "else" "endfor" "endif" ] @keyword

[ "!" "*" "/" "%" "+" "-" ">" ">=" "<" "<=" "==" "!=" "&&" "||" "=" "=>" "?" ":" (ellipsis) ] @operator

[ "{" "}" "[" "]" "(" ")" ] @punctuation.bracket
[ "." ".*" "," "[*]" ] @punctuation.delimiter

[ (quoted_template_start) (quoted_template_end) (template_literal) (heredoc_start) (heredoc_identifier) ] @string
[ (template_interpolation_start) (template_interpolation_end) (template_directive_start) (template_directive_end) (strip_marker) ] @punctuation.special

(numeric_lit) @number
[ (bool_lit) (null_lit) ] @constant
(comment) @comment
