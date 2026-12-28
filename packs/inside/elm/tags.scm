; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at ffcec2edeb99),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
(value_declaration (function_declaration_left (lower_case_identifier) @name)) @definition.function

(type_declaration ((upper_case_identifier) @name) ) @definition.type

(type_declaration (union_variant (upper_case_identifier) @name)) @definition.enum

(module_declaration 
    (upper_case_qid (upper_case_identifier)) @name
) @definition.module
