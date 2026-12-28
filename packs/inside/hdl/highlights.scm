; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
;; Keywords
[
  "CHIP"
  "IN"
  "OUT"
  "PARTS"
  "BUILTIN"
  "CLOCKED"
] @keyword

(identifier) @variable

(chip_definition
  name: (identifier) @function)

(in_section
  input_pin_name: (identifier) @variable.parameter)

(out_section
  output_pin_name: (identifier) @variable.parameter)

(builtin_body
  chip_name: (identifier) @function)

(clocked_body
  (identifier) @variable.parameter)

(part
  chip_name: (identifier) @function)

(connection
  part_pin: (identifier) @variable.other.member
  chip_pin: [
    (identifier) @variable.parameter
    (bus_identifier
      (identifier) @variable.parameter
      (number) @constant.numeric)
  ])

(bus_identifier
  (number) @constant.numeric)

;; Comments
(comment) @comment
