#!/usr/bin/env bash
# Generate the Windows icon (app.ico) and installer wizard art (sidebar BMP) for Protocol Bench.
# PLACEHOLDER branding (three linked nodes on the Bench dark theme) - replace with a real mark by
# dropping your own app.ico / wizard-sidebar-100.bmp (164x314, 24-bit BMP) in this folder.
# Needs rsvg-convert + ImageMagick.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
cat > "$tmp/fonts.conf" <<CONF
<?xml version="1.0"?><!DOCTYPE fontconfig SYSTEM "fonts.dtd">
<fontconfig><include ignore_missing="yes">/etc/fonts/fonts.conf</include>
<dir>$repo/pb-ui/assets/fonts</dir><cachedir>$tmp/fc</cachedir></fontconfig>
CONF
export FONTCONFIG_FILE="$tmp/fonts.conf"

mark() { # inner glyph, 256x256 box
cat <<'G'
<g stroke="#8a96aa" stroke-width="10" stroke-linecap="round" opacity="0.9">
  <line x1="68" y1="176" x2="128" y2="76"/><line x1="128" y1="76" x2="188" y2="176"/><line x1="68" y1="176" x2="188" y2="176"/>
</g>
<circle cx="128" cy="76" r="26" fill="#b8ff3c"/><circle cx="68" cy="176" r="26" fill="#ffb020"/><circle cx="188" cy="176" r="26" fill="#3cc8ff"/>
G
}
cat > "$tmp/icon.svg" <<SVG
<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256">
<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#1c2433"/><stop offset="1" stop-color="#0b0f15"/></linearGradient></defs>
<rect x="8" y="8" width="240" height="240" rx="52" fill="url(#g)" stroke="#2a3447" stroke-width="4"/>
$(mark)
</svg>
SVG
for s in 16 24 32 48 64 128 256; do rsvg-convert -w $s -h $s "$tmp/icon.svg" -o "$tmp/i$s.png"; done
magick "$tmp"/i{16,24,32,48,64,128,256}.png "$here/app.ico"

# Sidebar 164x314 (drawn at 2x)
cat > "$tmp/side.svg" <<SVG
<svg xmlns="http://www.w3.org/2000/svg" width="328" height="628" viewBox="0 0 328 628">
<defs><linearGradient id="bg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#1c2433"/><stop offset="0.55" stop-color="#121821"/><stop offset="1" stop-color="#0b0f15"/></linearGradient></defs>
<rect width="328" height="628" fill="url(#bg)"/>
<g transform="translate(64,60) scale(0.78)">$(mark)</g>
<text x="164" y="330" text-anchor="middle" font-family="Inter" font-weight="600" font-size="38" fill="#e8edf5">Protocol</text>
<text x="164" y="378" text-anchor="middle" font-family="Inter" font-weight="600" font-size="38" fill="#e8edf5">Bench</text>
<text x="164" y="420" text-anchor="middle" font-family="Inter" font-size="20" fill="#8a96aa">Agile Automation</text>
</svg>
SVG
rsvg-convert "$tmp/side.svg" -o "$tmp/side2x.png"
magick "$tmp/side2x.png" -resize 164x314\! -background "#121821" -alpha remove -alpha off BMP3:"$here/wizard-sidebar-100.bmp"
echo "wrote $here/app.ico and wizard-sidebar-100.bmp"
