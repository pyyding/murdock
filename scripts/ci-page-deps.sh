#!/bin/sh
# What crates/page, the program an HTML artifact runs in, builds against on Linux: the check and
# the release build it. The app itself links no web engine.
set -e
sudo apt-get install -y -qq libwebkit2gtk-4.1-dev libgtk-3-dev
