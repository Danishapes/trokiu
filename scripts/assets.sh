#!/usr/bin/env bash
# Descarga lo que la app incluye pero no vive en el repositorio y genera los
# íconos de cada tema. Hay que correrlo una vez antes de compilar la app.
#   Necesita: curl, rsvg-convert (librsvg) e ImageMagick (magick).
#   Íconos: Lucide (ISC) · Emojis: Twemoji (CC-BY 4.0) · Letras: Google Fonts (OFL / Apache 2.0)
set -e
cd "$(dirname "$0")/../crates/client/ui"
mkdir -p icons emoji/tw fonts

# Íconos (Lucide), rasterizados más grandes para pantallas con zoom
L=https://cdn.jsdelivr.net/npm/lucide-static@0.469.0/icons
for n in hash volume-2 mic mic-off headphones headphone-off phone phone-off video video-off monitor-up monitor-off settings users user-plus user-x plus message-circle smile-plus paperclip send-horizontal x check pencil trash-2 reply log-out file-text download chevron-down crown copy audio-waveform moon circle-minus eye-off layout-grid refresh-cw info pin link search bell bell-off inbox maximize minimize folder-open image-up ellipsis volume-x chevron-right lock shield arrow-up arrow-down music keyboard user laptop accessibility languages cpu cast gamepad-2 sparkles palette zap clock eye book-open flag brush house heart gift arrow-left; do
  [ -s icons/$n.svg ] && continue
  curl -fsSL "$L/$n.svg" -o icons/$n.svg
  sed -i 's/width="24"/width="48"/; s/height="24"/height="48"/' icons/$n.svg
done

# Emojis (Twemoji): las 8 reacciones rápidas y los incluidos (proto/src/lib.rs → EMOJIS)
T=https://cdn.jsdelivr.net/gh/jdecked/twemoji@15.1.0/assets/72x72
for pair in like:1f44d love:2764 laugh:1f602 wow:1f62e sad:1f622 fire:1f525 party:1f389 eyes:1f440; do
  name=${pair%%:*}; code=${pair##*:}
  [ -s emoji/$name.png ] || curl -fsSL "$T/$code.png" -o emoji/$name.png
done
for code in $(sed -n '/^pub const EMOJIS/,/^];/p' ../../proto/src/lib.rs | grep -o '"[0-9a-f-]\{4,\}"' | tr -d '"'); do
  [ -s emoji/tw/$code.png ] || curl -fsSL "$T/$code.png" -o emoji/tw/$code.png
done

# Letras de los temas (Google Fonts)
G=https://raw.githubusercontent.com/google/fonts/main
for f in ofl/vt323/VT323-Regular.ttf ofl/righteous/Righteous-Regular.ttf apache/specialelite/SpecialElite-Regular.ttf apache/luckiestguy/LuckiestGuy-Regular.ttf ofl/pacifico/Pacifico-Regular.ttf; do
  n=$(basename $f)
  [ -s fonts/$n ] || curl -fsSL "$G/$f" -o fonts/$n
done

# Íconos de cada tema: pixelados (Bloques), cuadrados (Pandemia), gordos (Tormenta), finos (Neón)
cd icons
mkdir -p pixel square fat thin
tmp=$(mktemp -d)
for f in *.svg; do
  n=${f%.svg}
  [ -s square/$f ] || sed -e 's/stroke-width="2"/stroke-width="2.6"/' -e 's/stroke-linecap="round"/stroke-linecap="square"/' -e 's/stroke-linejoin="round"/stroke-linejoin="miter"/' $f > square/$f
  [ -s fat/$f ] || sed -e 's/stroke-width="2"/stroke-width="3"/' $f > fat/$f
  [ -s thin/$f ] || sed -e 's/stroke-width="2"/stroke-width="1.5"/' $f > thin/$f
  if [ ! -s pixel/$n.png ]; then
    sed -e 's/stroke-width="2"/stroke-width="2.4"/' -e 's/stroke-linecap="round"/stroke-linecap="square"/' -e 's/stroke-linejoin="round"/stroke-linejoin="miter"/' $f > $tmp/px.svg
    rsvg-convert -w 16 -h 16 $tmp/px.svg -o $tmp/px.png
    magick $tmp/px.png -channel A -threshold 45% +channel pixel/$n.png
  fi
done
rm -rf $tmp
echo "listo: $(ls | grep -c svg) íconos, $(ls ../emoji/tw | wc -l) emojis, $(ls ../fonts | wc -l) letras"
