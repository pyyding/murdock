; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
[
  "and"
  "any"
  "as"
  "asc"
  "avg"
  "by"
  "class"
  "concat"
  "count"
  "desc"
  "else"
  "exists"
  "extends"
  "forall"
  "forex"
  "from"
  "if"
  "implements"
  "implies"
  "import"
  "in"
  "instanceof"
  "max"
  "min"
  "module"
  "newtype"
  "not"
  "or"
  "order"
  "rank"
  "select"
  "strictconcat"
  "strictcount"
  "strictsum"
  "sum"
  "then"
  "where"

  (predicate)
  (result)
  (specialId)
  (super)
  (this)
] @keyword

[
  "boolean"
  "float"
  "int"
  "date"
  "string"
] @type.builtin

(annotName) @attribute

[
  "<"
  "<="
  "="
  ">"
  ">="
  "-"
  "!="
  "/"
  "*"
  "%"
  "+"
  "::"
] @operator

[
  "("
  ")"
  "{"
  "}"
  "["
  "]"
] @punctuation.bracket

[
  ","
  "|"
] @punctuation.delimiter

(className) @type

(varName) @variable

(integer) @constant.numeric.integer
(float) @constant.numeric.float

[
  (false)
  (true)
] @constant.builtin.boolean

(string) @string

(aritylessPredicateExpr (literalId) @function)
(predicateName) @function

[
  (line_comment)
  (block_comment)
  (qldoc)
] @comment
