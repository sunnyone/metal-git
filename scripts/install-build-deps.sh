#!/bin/sh
# Installs what metal-git needs to build and to run its unit tests on
# Ubuntu 24.04. Run it as root. On another distribution, install the
# counterparts of these packages.
set -eu

export DEBIAN_FRONTEND=noninteractive

apt-get update

apt-get install -y --no-install-recommends \
  build-essential \
  ca-certificates \
  cmake \
  libgit2-dev \
  libglib2.0-dev-bin \
  libgtk-4-dev \
  libssl-dev \
  libxml2-utils \
  pkg-config

# The unit tests that open GTK windows need a display; xvfb gives them an X
# server where there is none, as in CI
apt-get install -y --no-install-recommends \
  xvfb
