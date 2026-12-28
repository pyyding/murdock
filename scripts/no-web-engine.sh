#!/bin/sh
# The app, its CLI and `serve` link no web engine on Linux: there an HTML artifact runs in a program of
# its own started only when a page is opened. crates/page links WebKitGTK; crates/page-inline draws the
# page for the app's own window, and links no engine either: it looks for the system's WPE WebKit when it
# starts. On macOS the page runs inside the app, in the system's own WKWebView driven directly
# (objc2-web-kit), and nothing else (docs/artifacts.md).
set -e
deps() {
  tree="$(cargo tree -p "$1" --locked -e normal,build --target "$2" --prefix none)"
  # A tree that does not name what is surely there was not read, and proves nothing.
  printf '%s\n' "$tree" | grep -q "^$3" || { echo "cargo tree did not list the crates of $1 for $2"; exit 1; }
  printf '%s\n' "$tree" | grep -E "^($4) " | sort -u || true
}
bundled='tao|webkit2gtk|javascriptcore-rs|soup3|gtk|webview2-com|[a-z0-9_-]*wpe[a-z0-9_-]*|servo[a-z0-9_-]*|cef[a-z0-9_-]*'
for t in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu; do
  found="$(deps murdock "$t" gpui "wry|objc2-web-kit|$bundled")"
  [ -z "$found" ] || { echo "murdock links a web engine on $t; it belongs in crates/page:"; echo "$found"; exit 1; }
  found="$(deps murdock-page-inline "$t" libc "wry|[a-z0-9_-]*webkit[a-z0-9_-]*|$bundled")"
  [ -z "$found" ] || { echo "murdock-page-inline links a web engine on $t; it must start without one:"; echo "$found"; exit 1; }
done
for t in aarch64-apple-darwin x86_64-apple-darwin; do
  found="$(deps murdock "$t" gpui "wry|$bundled")"
  [ -z "$found" ] || { echo "murdock links a web engine on $t besides the system's WebKit, driven through objc2-web-kit:"; echo "$found"; exit 1; }
done
