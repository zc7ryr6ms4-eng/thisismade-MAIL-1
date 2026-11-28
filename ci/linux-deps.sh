#!/usr/bin/env bash
# Build- und Testabhängigkeiten im Container (Ubuntu 26.04 bzw. Debian 13)
set -euxo pipefail
export DEBIAN_FRONTEND=noninteractive
apt-get update
apt-get install -y --no-install-recommends \
  build-essential pkg-config curl ca-certificates git \
  libgtk-4-dev libwebkitgtk-6.0-dev libssl-dev libdbus-1-dev \
  librsvg2-bin desktop-file-utils appstream \
  weston dbus dbus-x11 xvfb xauth fonts-inter fonts-dejavu-core
