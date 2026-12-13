# Trokiu

**Chat con servidores, canales, voz, video y pantalla compartida, hecho 100 % en Rust.**
App de escritorio nativa (sin navegador adentro) y servidor propio, pensado para gastar muy poca memoria:
la app usa unos **25–40 MB de RAM** con el chat abierto y el servidor unos **7 MB**.

![Chat de un servidor](docs/screenshots/chat.png)

| | |
|---|---|
| ![Tema Pandemia](docs/screenshots/tema-pandemia.png) | ![Tema Bloques](docs/screenshots/tema-bloques.png) |
| ![Tema Neón tropical](docs/screenshots/tema-neon.png) | ![Tema Tormenta](docs/screenshots/tema-tormenta.png) |
| ![Ajustes de apariencia](docs/screenshots/apariencia.png) | ![Crear un servidor con plantilla](docs/screenshots/plantillas.png) |
| ![Tarjeta de perfil](docs/screenshots/perfil.png) | ![Novedades después de actualizar](docs/screenshots/novedades.png) |

---

## Qué hace

**Mensajes**
- Servidores con categorías, canales de texto y de voz, y canales privados por rol.
- Mensajes privados y grupos de hasta 10 personas.
- Responder (clic en la cita para ir al mensaje original), editar, borrar, reenviar, fijar, marcar como no leído y copiar el enlace de un mensaje.
- Caja de texto de varias líneas (Shift+Enter), ↑ para editar tu último mensaje y bandeja de archivos antes de enviar (con spoiler).
- **Buscador** sin distinguir tildes, con filtros `de:`, `en:`, `tiene:`, `menciona:`, `antes:`, `después:`, `durante:` y `fijado:`, páginas, orden y palabras resaltadas.
- Reacciones y súper reacciones, emojis propios de cada servidor (usables en cualquier chat), hilos y menciones (`@persona`, `@rol`, `@everyone`).
- Hasta 10 archivos por mensaje, de hasta 4 GB, arrastrando o pegando; vistas previas de enlaces.
- Formato de texto: negrita, cursiva, código, citas, listas numeradas, `[texto](enlace)`, texto pequeño (`-#`), `#canales` clicables y spoilers (`||texto||`).
- Notas de voz grabadas desde la caja de texto, y audios (mp3, wav, ogg) que se reproducen en el chat.
- Mensajes sin leer guardados en el servidor (iguales en cualquier equipo).
- Silenciar canales, privados y servidores por un tiempo; ignorar @everyone por servidor; Alt+↑/↓ para cambiar de canal.

**Voz y video**
- Canales de voz y llamadas privadas o en grupo, con timbre y avisos de llamada perdida en el chat.
- Cancelación de eco acústico (también del sonido del PC: videos, música y juegos), filtro de ruido (RNNoise), volumen automático, pulsar para hablar y sensibilidad del micrófono.
- Cámara y pantalla compartida hasta 1440p a 60 fps, con el sonido del PC.
- Mesa de sonidos y volumen por persona.

**Comunidad y moderación**
- Roles con permisos, apodos, expulsar, banear y aislar; modo lento por canal y ceder el servidor.
- Banner, ícono y descripción del servidor (Ajustes del servidor → Vista general); foto propia para los grupos.
- Plantillas al crear un servidor (Juegos, Amigos, Estudio, Club, Creadores y Comunidad).
- Amigos, bloqueos, privacidad (quién te escribe y quién te agrega) y dispositivos con sesión abierta.
- Panel **Activo ahora** en Amigos: quién está jugando o en una sala de voz.

**La app**
- Ajustes a pantalla completa: perfil (banner, color, pronombres, sobre mí, foto por servidor), privacidad, sonidos de cada aviso, accesibilidad (tamaño de letra, reducir movimiento), atajos globales, formato de hora, modo streamer y juegos.
- **Temas**: Oscuro, Claro y Negro, y cuatro temas animados que cambian toda la interfaz (ver abajo).
- Animaciones suaves en botones, menús, avisos, reacciones y ventanas (se apagan con Reducir movimiento).
- Junto al reloj de Windows, arranca con el sistema, se actualiza sola y muestra las novedades de cada versión.
- Verificación en 2 pasos, buscador rápido (Ctrl+K) y notificaciones de Windows.

### Temas animados

Cada tema cambia colores, letras, esquinas, íconos, el fondo del chat, la barra de tu estado y la tarjeta de perfil (y algunos, los sonidos). Todos los dibujos están hechos con formas y SVG propios.

| Tema | Fondo animado | Tu estado | Tarjeta de perfil |
|---|---|---|---|
| **Pandemia** (terror de supervivencia) | sangre que gotea, manchas, luz que falla y un zombi que pasa | monitor de latidos: BIEN / CUIDADO / PELIGRO | expediente con líneas de monitor y borde que late |
| **Bloques** (mundo de cubos) | suelo de pasto y tierra, nubes, cubos flotando, orbes y un slime | corazones y barra de experiencia | marco de cuadritos y nivel |
| **Neón tropical** (ciudad de playa de los 80) | atardecer, palmeras, cuadrícula de neón que avanza y letreros que fallan | estado en letra de neón | borde de neón que cambia de color |
| **Tormenta** (isla con tormenta) | nubes, anillo que se cierra, rayos y destellos | vida y escudo | rareza según la antigüedad, con brillo |

Las animaciones usan un solo reloj a 30 cuadros por segundo que solo corre con un tema animado puesto y se apaga con *Reducir el movimiento*.

---

## Tecnologías

| Parte | Con qué |
|---|---|
| Lenguaje | Rust (edición 2024), un workspace con 3 crates (~23 000 líneas de Rust y ~11 000 de Slint) |
| Interfaz | [Slint](https://slint.dev) 1.19 con el **renderizador por software** y winit (sin OpenGL ni navegador) |
| Servidor | [axum](https://github.com/tokio-rs/axum) + WebSockets sobre [tokio](https://tokio.rs) |
| Base de datos | SQLite (modo WAL) con [sqlx](https://github.com/launchbadge/sqlx) y migraciones propias |
| Contraseñas y 2 pasos | Argon2 · TOTP propio (RFC 6238) |
| Voz | SFU propio por **UDP** (con respaldo por WebSocket), cifrado ChaCha20‑Poly1305, [Opus](https://opus-codec.org) a 64 kbps con FEC, cancelación de eco ([sonora](https://crates.io/crates/sonora), el AEC3 de WebRTC en Rust), RNNoise ([nnnoiseless](https://github.com/jneem/nnnoiseless)) y audio con [cpal](https://github.com/RustAudio/cpal) (WASAPI) |
| Video | H.264 con [OpenH264](https://github.com/ralfbiedert/openh264-rs), cámara con [nokhwa](https://github.com/l1npengtul/nokhwa), pantalla con [xcap](https://github.com/nashaofu/xcap) y sonido del PC con *process loopback* de Windows |
| Instalador | NSIS, compilado en Linux para Windows (`x86_64-pc-windows-gnu`) |
| Despliegue | binario estático (musl) + systemd + Caddy (HTTPS) en un VPS |

---

## Cómo está hecho

```mermaid
flowchart LR
    subgraph App["App de escritorio (Slint)"]
        UI[Interfaz] --> Estado[Estado en Rust]
        Estado --> Red[Hilo de red<br/>WebSocket]
        Estado --> Voz[Motor de voz<br/>Opus + AEC + RNNoise]
        Estado --> Video[Video<br/>H.264]
    end
    subgraph Servidor["Servidor (axum)"]
        WS[WebSockets] --> DB[(SQLite)]
        SFU[SFU de voz y video<br/>UDP]
        API[Archivos y<br/>actualizaciones]
    end
    Red <-->|JSON| WS
    Voz <-->|UDP cifrado| SFU
    Video <-->|UDP cifrado| SFU
```

- **`crates/proto`**: los mensajes que comparten la app y el servidor (serde), reglas de nombres, permisos, plantillas y el formato de los paquetes de voz y video.
- **`crates/server`**: WebSockets con una tabla de rutas exhaustiva (cada mensaje nuevo tiene que tener su manejador), base de datos en módulos, caché de permisos por servidor, SFU que reenvía audio y video sin decodificarlos, subida de archivos con caducidad, vista previa de enlaces protegida contra SSRF y entrega de actualizaciones.
- **`crates/client`**: la interfaz en archivos `.slint` pequeños (vistas, ventanas, ajustes y temas, cada uno en su archivo) y el estado en Rust dividido en módulos (mensajes, voz, llamadas, ajustes, temas…). La red, la voz y el video corren en hilos propios y nunca bloquean la ventana.

**Decisiones importantes**
- *Nativo y por software*: la app dibuja todo sin GPU ni motor web; por eso gasta tan poca RAM.
- *SFU propio*: el servidor solo reenvía; cada quien codifica y decodifica. Si el UDP está bloqueado, la voz pasa por el WebSocket.
- *El video no se atrasa*: solo la última imagen de cada persona espera a la pantalla, los búferes UDP son grandes, y si se pierde una imagen entera se pide una completa en vez de mostrar algo corrupto.
- *La voz se recupera*: Opus manda una copia ligera del paquete anterior (FEC) y la app la usa cuando uno se pierde.
- *Actualizaciones*: el servidor publica la versión y el instalador; la app lo descarga, se reinstala en silencio y muestra qué hay de nuevo.

**Pruebas**
- Pruebas unitarias en los tres crates: formato de texto, búfer de voz, recuperación de paquetes, video, remuestreo, temas, sonidos, plantillas…
- 10 pruebas de punta a punta (`crates/server/examples/*_smoke.rs`) que levantan un servidor de verdad y simulan varios usuarios: cuentas, voz, amigos, moderación, mensajes, privacidad y plantillas. El instalador del servidor las corre antes de reemplazar la versión en producción.

---

## Compilar y probar

Requisitos: Rust estable, CMake (para Opus), y `curl`, `librsvg` (`rsvg-convert`) e ImageMagick para los recursos.

```bash
# 1) Bajar íconos, emojis y letras, y generar los íconos de cada tema
bash scripts/assets.sh

# 2) Servidor (puerto 8720; voz y video por UDP en 8730)
cargo run --release -p trokiu-server

# 3) App, apuntando a tu servidor
TROKIU_SERVER=ws://127.0.0.1:8720/ws cargo build --release -p trokiu
#    o compilada desde Linux para Windows (mingw-w64)
cargo build --release -p trokiu --target x86_64-pc-windows-gnu

# Pruebas
cargo test --release
cargo run --release -p trokiu-server --example smoke -- ws://127.0.0.1:8720/ws
```

| Variable | Para qué | Por defecto |
|---|---|---|
| `TROKIU_SERVER` (al compilar la app) | servidor al que se conecta la app | `ws://127.0.0.1:8720/ws` |
| `TROKIU_ADDR` | dirección del servidor | `0.0.0.0:8720` |
| `TROKIU_VOICE_PORT` | puerto UDP de voz y video | `8730` |
| `TROKIU_DB` | base de datos | `sqlite://trokiu.db` |
| `TROKIU_FILES` | carpeta de archivos subidos | `files` |
| `TROKIU_DIST` | carpeta con `version.txt` y el instalador (actualizaciones) | `dist` |

Para un servidor en internet, `deploy/vps/install.sh` (con `TROKIU_DOMAIN=chat.midominio.com`) instala el servicio de systemd, corre todas las pruebas con un servidor temporal y añade el bloque de Caddy para HTTPS.

---

## Créditos de terceros

- Íconos: [Lucide](https://lucide.dev) (ISC).
- Emojis: [Twemoji](https://github.com/jdecked/twemoji), © Twitter y colaboradores, [CC‑BY 4.0](https://creativecommons.org/licenses/by/4.0/).
- Letras de los temas: VT323, Righteous y Pacifico (SIL Open Font License); Special Elite y Luckiest Guy (Apache 2.0), de [Google Fonts](https://fonts.google.com).
- Los temas se inspiran en el estilo de algunos videojuegos (en la app dicen "Estilo …"), pero no usan logos, personajes, imágenes, letras ni sonidos de ningún juego: todo está dibujado y sintetizado desde cero. Las marcas mencionadas son de sus dueños.

## Licencia

[MIT](LICENSE)
