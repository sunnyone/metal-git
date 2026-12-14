#!/bin/sh
# Installs what metal-git's end-to-end tests need on Ubuntu 24.04, on top
# of scripts/install-build-deps.sh. Run it as root. On another
# distribution, install the counterparts of these packages.
set -eu

export DEBIAN_FRONTEND=noninteractive

apt-get update

# What waydriver needs to drive the app through AT-SPI in a headless Mutter
# session, as listed in its Getting Started
# (https://waydriver.io/getting-started.html)
apt-get install -y --no-install-recommends \
  pkg-config \
  libglib2.0-dev \
  libgstreamer1.0-dev \
  libgstreamer-plugins-base1.0-dev \
  mutter \
  pipewire \
  wireplumber \
  gstreamer1.0-plugins-base \
  gstreamer1.0-plugins-good \
  gstreamer1.0-pipewire \
  at-spi2-core \
  dbus

# What the tests add: git to check the repository, and librsvg2-common to
# draw the app's icons, so that the screenshot of a failed test is readable
apt-get install -y --no-install-recommends \
  git \
  librsvg2-common
