; Spring front doors, for `murdock intel entrypoints` (docs/code-intelligence.md, "Front doors").
;
; Captures: @door.route | @door.job | @door.listener on the declaration, @name its name,
; @verb and @path where the annotation says them. @prefix on a container with @prefix.path
; puts that path in front of every route inside it.

; @GetMapping("/{id}") / @PostMapping / … with or without a path, named or positional.
(method_declaration
  (modifiers
    (annotation
      name: (identifier) @verb
      (#match? @verb "^(Get|Post|Put|Delete|Patch)Mapping$")
      arguments: (annotation_argument_list
        [(string_literal) @path
         (element_value_pair key: (identifier) @_k (#match? @_k "^(value|path)$") value: (string_literal) @path)])?))
  name: (identifier) @name) @door.route

(method_declaration
  (modifiers
    (marker_annotation
      name: (identifier) @verb
      (#match? @verb "^(Get|Post|Put|Delete|Patch)Mapping$")))
  name: (identifier) @name) @door.route

; @RequestMapping on a method: the verb, if any, is inside it (`method = RequestMethod.POST`).
(method_declaration
  (modifiers
    (annotation
      name: (identifier) @_rm (#eq? @_rm "RequestMapping")
      arguments: (annotation_argument_list) @verb))
  name: (identifier) @name) @door.route

; …and its path, when it names one: `@RequestMapping(value = "/{id}", method = …)`.
(method_declaration
  (modifiers
    (annotation
      name: (identifier) @_rm (#eq? @_rm "RequestMapping")
      arguments: (annotation_argument_list
        [(string_literal) @path
         (element_value_pair key: (identifier) @_k (#match? @_k "^(value|path)$") value: (string_literal) @path)])))
  name: (identifier) @name) @door.route

; @RequestMapping("/v1/orders") on the class: the prefix of every route in it.
(class_declaration
  (modifiers
    (annotation
      name: (identifier) @_rm (#eq? @_rm "RequestMapping")
      arguments: (annotation_argument_list
        [(string_literal) @prefix.path
         (element_value_pair key: (identifier) @_k (#match? @_k "^(value|path)$") value: (string_literal) @prefix.path)]))))
  @prefix

(method_declaration
  (modifiers [(annotation name: (identifier) @_s) (marker_annotation name: (identifier) @_s)]
    (#eq? @_s "Scheduled"))
  name: (identifier) @name) @door.job

(method_declaration
  (modifiers [(annotation name: (identifier) @_l) (marker_annotation name: (identifier) @_l)]
    (#match? @_l "^(KafkaListener|RabbitListener|JmsListener|SqsListener|EventListener|StreamListener)$"))
  name: (identifier) @name) @door.listener
