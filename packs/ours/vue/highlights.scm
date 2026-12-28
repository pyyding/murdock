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

(interpolation) @punctuation.special
(interpolation (raw_text) @none)
(directive_name) @keyword
(directive_attribute [ ":" "." "@" "#" ] @punctuation.special)
(directive_value) @attribute
(dynamic_directive_inner_value) @variable
(directive_modifier) @function
; What a directive holds is code: the injection colours it.
(directive_attribute (quoted_attribute_value (attribute_value) @none))
