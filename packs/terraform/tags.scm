; Murdock's declarations for Terraform. A block of its own kind holds what it declares, so that `var.name` finds a
; variable, `local.name` a local value and `aws_vpc.main` the resource.
((block . (identifier) @kind @name . (string_lit (template_literal) @of) . (block_start)) @def.module (#any-of? @kind "variable" "output" "module"))
((block . (identifier) @kind . (string_lit (template_literal) @name) @def.constant . (block_start)) (#any-of? @kind "variable" "output" "module"))
((block . (identifier) @kind @name) @def.module (#eq? @kind "locals"))
((block . (identifier) @kind (body (attribute . (identifier) @name) @def.constant)) (#eq? @kind "locals"))
((block . (identifier) @kind . (string_lit (template_literal) @name) . (string_lit)) @def.type (#any-of? @kind "resource" "data" "ephemeral"))
((block . (identifier) @kind . (string_lit) . (string_lit (template_literal) @name) @def.constant) (#any-of? @kind "resource" "data" "ephemeral"))
