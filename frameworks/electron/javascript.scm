; Electron front doors, for `murdock intel entrypoints` (docs/code-intelligence.md §12).
; The renderer reaches the main process only through IPC channels, so a channel's handler is a
; front door. Registered by a call: the door is the call's span.

; ipcMain.handle('channel', …) / ipcMain.on / ipcMain.once
(call_expression
  function: (member_expression
    object: (identifier) @_m (#eq? @_m "ipcMain")
    property: (property_identifier) @verb (#match? @verb "^(handle|handleOnce|on|once)$"))
  arguments: (arguments . (string) @path . (_))) @door.ipc

; The usual typed wrappers around them: ipcMainHandle('channel', …), ipcMainOn, handleIpc …
(call_expression
  function: (identifier) @verb (#match? @verb "^(ipcMain(Handle|On|Once)|handleIpc|onIpc|registerIpcHandler)$")
  arguments: (arguments . (string) @path . (_))) @door.ipc
