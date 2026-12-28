; Murdock's own: what RUN runs is for the shell.
((shell_command) @injection.content
 (#set! injection.language "bash") (#set! injection.include-children))
