; JAX-RS front doors, for `murdock intel entrypoints` (docs/code-intelligence.md, "Front doors").
;
; A resource method is an HTTP-method annotation (@GET, @POST, …) with an optional @Path; the
; class's @Path is the prefix of every route in it. A sub-resource locator — @Path with no HTTP
; method, returning the class that answers — is a @mount: the engine puts its path (under the
; prefixes around it) in front of every route of that class, wherever it is written.

; @GET / @POST / … with or without @Path, the two in either order.
(method_declaration
  (modifiers
    (marker_annotation
      name: (identifier) @verb
      (#match? @verb "^(GET|POST|PUT|DELETE|PATCH|HEAD|OPTIONS)$")))
  name: (identifier) @name) @door.route

(method_declaration
  (modifiers
    (marker_annotation
      name: (identifier) @verb
      (#match? @verb "^(GET|POST|PUT|DELETE|PATCH|HEAD|OPTIONS)$"))
    (annotation
      name: (identifier) @_p (#eq? @_p "Path")
      arguments: (annotation_argument_list (string_literal) @path)))
  name: (identifier) @name) @door.route

(method_declaration
  (modifiers
    (annotation
      name: (identifier) @_p (#eq? @_p "Path")
      arguments: (annotation_argument_list (string_literal) @path))
    (marker_annotation
      name: (identifier) @verb
      (#match? @verb "^(GET|POST|PUT|DELETE|PATCH|HEAD|OPTIONS)$")))
  name: (identifier) @name) @door.route

; @Path("/v3") on the class (or interface): the prefix of every route in it.
(class_declaration
  (modifiers
    (annotation
      name: (identifier) @_p (#eq? @_p "Path")
      arguments: (annotation_argument_list (string_literal) @prefix.path)))) @prefix

(interface_declaration
  (modifiers
    (annotation
      name: (identifier) @_p (#eq? @_p "Path")
      arguments: (annotation_argument_list (string_literal) @prefix.path)))) @prefix

; Sub-resource locators. `Class<CatalogApi> catalog()`:
(method_declaration
  (modifiers
    (annotation
      name: (identifier) @_p (#eq? @_p "Path")
      arguments: (annotation_argument_list (string_literal) @mount.path)))
  type: (generic_type
    (type_identifier) @_c (#eq? @_c "Class")
    (type_arguments (type_identifier) @mount.target))) @mount

; `Class<?> catalog() { return CatalogApi.class; }`:
(method_declaration
  (modifiers
    (annotation
      name: (identifier) @_p (#eq? @_p "Path")
      arguments: (annotation_argument_list (string_literal) @mount.path)))
  body: (block
    (return_statement (class_literal (type_identifier) @mount.target)))) @mount

; `CatalogApi catalog()`, returning the resource itself (a method that is a route is dropped):
(method_declaration
  (modifiers
    (annotation
      name: (identifier) @_p (#eq? @_p "Path")
      arguments: (annotation_argument_list (string_literal) @mount.path)))
  type: (type_identifier) @mount.target) @mount

; Jobs and listeners are other packs' (spring-web): JAX-RS has none.
