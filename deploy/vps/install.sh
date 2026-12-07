#!/bin/bash
# Instala o actualiza Trokiu en el VPS. Solo AÑADE un bloque al Caddyfile.
set -eo pipefail
D=/tmp/trokiu-deploy
# Dominio público del servidor (p. ej. chat.midominio.com), lo pasa quien despliega
: "${TROKIU_DOMAIN:?Falta TROKIU_DOMAIN (el dominio del servidor)}"

echo "=== prueba completa con un servidor temporal (no toca la base real)"
# Por si quedó uno de una prueba anterior (solo los de prueba, nunca /opt/trokiu)
pkill -f '^/tmp/trokiu-deploy/trokiu-server' 2>/dev/null || true
sleep 0.5
rm -rf /tmp/trokiu-test && mkdir -p /tmp/trokiu-test
cd /tmp/trokiu-test
# Versión de mentira para probar las actualizaciones
mkdir -p dist && echo 9.9.9 > dist/version.txt && head -c 2000 /dev/zero > dist/TrokiuSetup.exe
TROKIU_ADDR=127.0.0.1:8721 TROKIU_VOICE_PORT=8731 TROKIU_DB=sqlite://test.db $D/trokiu-server >/tmp/trokiu-test/log 2>&1 &
TEST_PID=$!   # el PID del servidor mismo (no de una subshell)
cd /
sleep 1
if ! kill -0 $TEST_PID 2>/dev/null; then echo "el servidor de prueba no arrancó:"; tail -3 /tmp/trokiu-test/log; exit 1; fi
if ! { $D/smoke ws://127.0.0.1:8721/ws | tail -1 && $D/voice_smoke ws://127.0.0.1:8721/ws | tail -1 && $D/social_smoke 127.0.0.1:8721 | tail -1 && $D/mod_smoke 127.0.0.1:8721 | tail -1 && $D/msg_smoke 127.0.0.1:8721 | tail -1 && $D/v8_smoke 127.0.0.1:8721 | tail -1 && $D/v9_smoke 127.0.0.1:8721 | tail -1 && $D/v92_smoke 127.0.0.1:8721 | tail -1 && $D/v94_smoke 127.0.0.1:8721 | tail -1 && $D/v95_smoke 127.0.0.1:8721 | tail -1; }; then kill $TEST_PID; tail /tmp/trokiu-test/log; exit 1; fi
kill $TEST_PID; wait $TEST_PID 2>/dev/null || true
rm -rf /tmp/trokiu-test

echo "=== instalar"
id trokiu >/dev/null 2>&1 || useradd --system --home-dir /var/lib/trokiu --shell /usr/sbin/nologin trokiu
install -d -o trokiu -g trokiu -m 750 /var/lib/trokiu
install -d -m 755 /opt/trokiu
systemctl stop trokiu 2>/dev/null || true
install -m 755 $D/trokiu-server /opt/trokiu/trokiu-server
# Último instalador de la app (para que se actualice sola y para la página de descarga)
if [ -f $D/TrokiuSetup.exe ] && [ -f $D/version.txt ]; then
  install -d -o trokiu -g trokiu -m 755 /var/lib/trokiu/dist
  install -o trokiu -g trokiu -m 644 $D/TrokiuSetup.exe $D/version.txt /var/lib/trokiu/dist/
  echo "instalador publicado: $(cat $D/version.txt)"
fi
if [ ! -f /var/lib/trokiu/trokiu.db ] && [ -f $D/trokiu.db ]; then
  cp $D/trokiu.db* /var/lib/trokiu/
  chown trokiu:trokiu /var/lib/trokiu/trokiu.db*
  echo "base de datos migrada desde la laptop"
fi
install -m 644 $D/trokiu.service /etc/systemd/system/trokiu.service
systemctl daemon-reload
systemctl enable --now trokiu 2>&1 | tail -1
sleep 1
systemctl is-active trokiu
echo -n "salud: "; curl -s 127.0.0.1:8720/health; echo

echo "=== Caddy"
if grep -qF "$TROKIU_DOMAIN {" /etc/caddy/Caddyfile; then
  echo "el bloque de Trokiu ya existía"
else
  BK=/etc/caddy/Caddyfile.backup-$(date +%Y%m%d-%H%M%S)
  cp /etc/caddy/Caddyfile "$BK"
  sed "s/DOMINIO/$TROKIU_DOMAIN/" $D/caddy-block >> /etc/caddy/Caddyfile
  if ! caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile >/tmp/caddy-validate.log 2>&1; then
    cp "$BK" /etc/caddy/Caddyfile
    echo "CADDY NO VALIDÓ: se restauró la copia $BK"; tail -5 /tmp/caddy-validate.log
    exit 1
  fi
  echo "bloque añadido (copia en $BK)"
fi
systemctl reload caddy && echo "caddy recargado"
rm -rf $D
