#!/bin/sh
# Renders the home-screen icons (US-6) from icon.svg; needs rsvg-convert
# (librsvg). The PNGs are committed, so a build needs neither.
set -eu
cd "$(dirname "$0")"
rsvg-convert -w 192 -h 192 icon.svg -o icon-192.png
rsvg-convert -w 512 -h 512 icon.svg -o icon-512.png
rsvg-convert -w 180 -h 180 icon.svg -o apple-touch-icon.png
