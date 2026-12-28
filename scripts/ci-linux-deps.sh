#!/bin/sh
set -e
sudo apt-get update -qq
sudo apt-get install -y -qq build-essential cmake pkg-config git curl ca-certificates \
  libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libx11-xcb-dev \
  libfontconfig-dev libfreetype-dev libssl-dev libdbus-1-dev
