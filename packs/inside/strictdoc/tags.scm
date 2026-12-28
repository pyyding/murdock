; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
(document_config
  uid: (uid_string) @name) @definition.module

(section_body
  title: (single_line_string) @name) @definition.constant

(sdoc_node_field_uid
  uid: (uid_string) @name) @definition.struct

(sdoc_composite_node_opening
  node_type_opening: (sdoc_composite_node_type_name) @name) @definition.struct

(grammar_field_title
  title: (field_name) @name) @definition.field
