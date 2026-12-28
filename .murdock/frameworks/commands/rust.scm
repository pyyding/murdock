; cmd("diff", diff, …), moves("fold", fold_cmd, …)
(array_expression
  (call_expression
    function: (identifier) @_f (#any-of? @_f "cmd" "moves")
    arguments: (arguments . (string_literal) @path)) @door.command)

; ["auto-merge", head, …] => …
(function_item
  name: (identifier) @_f (#eq? @_f "pr_cmd")
  body: (block
    (expression_statement
      (match_expression
        body: (match_block
          (match_arm
            pattern: (match_pattern
              [(slice_pattern . (string_literal) @path)
               (or_pattern (or_pattern (slice_pattern . (string_literal) @path)))
               (or_pattern (slice_pattern . (string_literal) @path))])) @door.pr))))
  (#not-match? @path "^\"-"))

; [verb @ ("approve" | "request-changes" | "send-review"), args @ ..] => … is one arm: one door
(match_arm
  pattern: (match_pattern (slice_pattern . (captured_pattern) @_v (#match? @_v "\"approve\"")))
  (#set! path "approve, request-changes, send-review")) @door.pr

(match_arm
  pattern: (match_pattern (slice_pattern . (captured_pattern) @_v (#match? @_v "^field @ [(]\"title\"")))
  (#set! path "title, description")) @door.pr
