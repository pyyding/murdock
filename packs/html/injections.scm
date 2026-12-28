; Murdock's: the languages inside an HTML file. A <script> is JavaScript (or what its type says
; a module is), a <style> is CSS, which the SCSS pack reads.

((script_element
  (raw_text) @injection.content)
 (#set! injection.language "javascript"))

((style_element
  (raw_text) @injection.content)
 (#set! injection.language "css"))
