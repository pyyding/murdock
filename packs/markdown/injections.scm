; Murdock's: a fenced code block is read in the language its info string names (```rust),
; through `Lang::injected`, which knows the usual aliases (js, ts, sh, py, yml …).

(fenced_code_block
  (info_string
    (language) @injection.language)
  (code_fence_content) @injection.content)
