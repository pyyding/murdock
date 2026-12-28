; The grammar is Java's with Groovy's own on top, and so are these colours: packs/java/highlights.scm, then the rest.

; Variables

(identifier) @variable

; Methods

(method_declaration
  name: (identifier) @function.method)
(method_invocation
  name: (identifier) @function.method)
(super) @function.builtin

; Annotations

(annotation
  name: (identifier) @attribute)
(marker_annotation
  name: (identifier) @attribute)

"@" @operator

; Types

(type_identifier) @type

(interface_declaration
  name: (identifier) @type)
(class_declaration
  name: (identifier) @type)
(enum_declaration
  name: (identifier) @type)

((field_access
  object: (identifier) @type)
 (#match? @type "^[A-Z]"))
((scoped_identifier
  scope: (identifier) @type)
 (#match? @type "^[A-Z]"))
((method_invocation
  object: (identifier) @type)
 (#match? @type "^[A-Z]"))
((method_reference
  . (identifier) @type)
 (#match? @type "^[A-Z]"))

(constructor_declaration
  name: (identifier) @type)

[
  (boolean_type)
  (integral_type)
  (floating_point_type)
  (floating_point_type)
  (void_type)
] @type.builtin

; Constants

((identifier) @constant
 (#match? @constant "^_*[A-Z][A-Z\\d_]+$"))

; Builtins

(this) @variable.builtin

; Literals

[
  (hex_integer_literal)
  (decimal_integer_literal)
  (octal_integer_literal)
  (decimal_floating_point_literal)
  (hex_floating_point_literal)
] @number

[
  (character_literal)
  (string_literal)
] @string
(escape_sequence) @string.escape

[
  (true)
  (false)
  (null_literal)
] @constant.builtin

[
  (line_comment)
  (block_comment)
] @comment

; Keywords

[
  "abstract"
  "assert"
  "break"
  "case"
  "catch"
  "class"
  "continue"
  "default"
  "do"
  "else"
  "enum"
  "exports"
  "extends"
  "final"
  "finally"
  "for"
  "if"
  "implements"
  "import"
  "instanceof"
  "interface"
  "module"
  "native"
  "new"
  "non-sealed"
  "open"
  "opens"
  "package"
  "permits"
  "private"
  "protected"
  "provides"
  "public"
  "requires"
  "record"
  "return"
  "sealed"
  "static"
  "strictfp"
  "switch"
  "synchronized"
  "throw"
  "throws"
  "to"
  "transient"
  "transitive"
  "try"
  "uses"
  "volatile"
  "when"
  "while"
  "with"
  "yield"
] @keyword


[";" "," "." "(" ")" "[" "]" "{" "}" "::" "..." "?" ":"] @punctuation
[
  "=" "+" "-" "*" "/" "%" "!" "~" "<" ">" "&" "|" "^"
  "==" "!=" "<=" ">=" "&&" "||" "++" "--" "<<" ">>" ">>>"
  "+=" "-=" "*=" "/=" "%=" "&=" "|=" "^=" "<<=" ">>=" ">>>="
  "->"
] @operator
"@interface" @keyword
; The angle brackets of a generic hold a type, not a comparison.
(type_arguments ["<" ">"] @punctuation)
(type_parameters ["<" ">"] @punctuation)
; The class an import ends on: the bundled query colours a capitalised *scope*, so every
; import reads as a path of variables with its own name among them.
((scoped_identifier name: (identifier) @type)
 (#match? @type "^[A-Z]")
 (#not-match? @type "^_*[A-Z][A-Z\\d_]+$"))
; A field in shouting case is a constant, and the bundled query already said so.
((field_access field: (identifier) @property)
 (#not-match? @property "^_*[A-Z][A-Z\\d_]+$"))
((field_declaration declarator: (variable_declarator name: (identifier) @property))
 (#not-match? @property "^_*[A-Z][A-Z\\d_]+$"))

; Groovy's own: `implementation "a:b:1"`, `tasks.register("x") { … }`, `[name: "x"]`.
(juxt_function_call name: (identifier) @function.method)
(juxt_function_call name: (field_access field: (identifier) @function.method))
[ "def" "in" "as" ] @keyword
