#!/bin/sh
# What the check runs and a build does not need: the recordings the tests make, a font of those gpui draws with (Noto
# Sans), the page checks' screen, and what types the Mac's code.
set -e
sudo apt-get install -y -qq ffmpeg sqlite3 fontconfig fonts-noto-core iproute2 xvfb clang llvm
