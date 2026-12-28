; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
(comment) @comment

(directive) @attribute

(rule (unknownDirective) @attribute) @diagnostic.error

(userAgent) @namespace

(value) @string

((value) @string.special.path
  (#match? @string.special.path "^/"))

((value) @ui.text.directory
  (#match? @ui.text.directory "^/.+/$"))

((value) @operator
  (#match? @operator "\\*"))

(rule
  (directive (sitemap))
  (value) @string.special.url)

(rule
  (directive (crawlDelay))
  (value) @constant.numeric.integer)

":" @punctuation.delimiter
