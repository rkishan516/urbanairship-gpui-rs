#!/bin/bash
# The system libraries that GPUI needs to build on Ubuntu.
set -euo pipefail
sudo apt-get update
sudo apt-get install -y --no-install-recommends \
  libfontconfig-dev libwayland-dev libx11-xcb-dev libxkbcommon-x11-dev
