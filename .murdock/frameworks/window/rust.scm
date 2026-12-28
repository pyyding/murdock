; .on_action(cx.listener(|this, _: &Refresh, …| …))
(call_expression
  function: (field_expression field: (field_identifier) @_f (#eq? @_f "on_action"))
  arguments: (arguments
    (call_expression
      arguments: (arguments
        (closure_expression
          parameters: (closure_parameters
            (parameter type: (reference_type type: [
              (type_identifier) @path
              (scoped_type_identifier name: (type_identifier) @path)]))))))) @door.key)

; .on_action(cx.listener(Self::copy_selection))
(call_expression
  function: (field_expression field: (field_identifier) @_f (#eq? @_f "on_action"))
  arguments: (arguments
    (call_expression
      arguments: (arguments (scoped_identifier name: (identifier) @path))) @door.key))

; fn media_pane(&self, t: &Theme, …) -> Div
(function_item
  name: (identifier) @name (#match? @name "_pane$")
  parameters: (parameters
    (self_parameter) .
    (parameter type: (reference_type type: (type_identifier) @_t (#eq? @_t "Theme"))))) @door.settings

(function_item name: (identifier) @name (#match? @name "_modal$")) @door.dialog

; The rest has no shape of its own: `intel_own_packs` fails when one of these names is gone.
(function_item name: (identifier) @name
  (#any-of? @name "render_palette" "render_keys" "render_connect" "render_viewer" "composer_card" "feedback_card" "crash_card" "land_ask_card")) @door.dialog

(function_item name: (identifier) @name
  (#any-of? @name "render_home" "render_prs" "render_history" "render_diff" "render_read" "render_how" "render_top" "artifacts_panel" "run_menu" "palette_take")) @door.view

(function_item name: (identifier) @name
  (#any-of? @name "hear_links" "start_links" "open_link" "queue_urls")) @door.link

(function_item name: (identifier) @name
  (#any-of? @name "watch_browser" "watch_themes" "watch_online" "watch_releases" "watch_seen" "start_watch" "start_reports" "start_updates" "keep_asked" "follow_run")) @door.clock

(function_item name: (identifier) @name (#any-of? @name "main")) @door.start
