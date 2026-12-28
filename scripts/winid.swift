import CoreGraphics

let tallerThanTheMenuBar = 200.0
let pid = Int32(CommandLine.arguments[1]) ?? -1
let windows = CGWindowListCopyWindowInfo([.optionAll], kCGNullWindowID) as? [[String: Any]] ?? []
var best: (area: Double, number: Any)? = nil
for w in windows where (w[kCGWindowOwnerPID as String] as? Int32) == pid && (w[kCGWindowLayer as String] as? Int) == 0 {
  let bounds = w[kCGWindowBounds as String] as? [String: Any] ?? [:]
  let (width, height) = (bounds["Width"] as? Double ?? 0, bounds["Height"] as? Double ?? 0)
  if height > tallerThanTheMenuBar, let n = w[kCGWindowNumber as String], width * height > (best?.area ?? 0) {
    best = (width * height, n)
  }
}
if let best { print(best.number) }
