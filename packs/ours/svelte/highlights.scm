; Murdock's own. The queries of its makers build on another editor's for HTML.

(tag_name) @tag
(erroneous_end_tag_name) @tag
(comment) @comment
(attribute_name) @attribute
(quoted_attribute_value) @string
(attribute_value) @string
[ "<" ">" "</" "/>" ] @punctuation.bracket
"=" @operator
; A component of the person's own, which begins with a capital.
((tag_name) @type (#match? @type "^[A-Z]"))

[ "as" "key" "html" "snippet" "render" "const" "if" "else" "then" "each" "await" "catch" "debug" ] @keyword
[ "{" "}" ] @punctuation.bracket
[ "#" ":" "/" "@" ] @punctuation.special
