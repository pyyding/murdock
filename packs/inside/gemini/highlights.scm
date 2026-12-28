; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
(link) @punctuation.bracket
(link 
  label: (text) @markup.link.label)
(link
  uri: (uri) @markup.link.url)

[
  (start_pre)
  (pre)
  (end_pre)
] @markup.raw.block
(start_pre
  alt: (text) @label)

(heading1
  (text) @markup.heading.1) @markup.heading.marker
(heading2
  (text) @markup.heading.2) @markup.heading.marker
(heading3
  (text) @markup.heading.3) @markup.heading.marker

(ulist
  (indicator) @markup.list.unnumbered) 
(quote
  (indicator) @markup.quote
  (text) @markup.italic)
