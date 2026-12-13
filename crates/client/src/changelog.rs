//! Lo nuevo de cada versión: Ajustes → Novedades, y la hoja que sale una vez
//! después de actualizar. La primera es la versión actual.
//!
//! Las notas son públicas: se escriben para cualquier usuario, en tono neutro.
//! Las versiones que solo corrigen fallos llevan `notify: false` y no muestran
//! la hoja (solo aparecen en la lista de Ajustes).

pub struct Release {
    pub version: &'static str,
    pub date: &'static str,
    pub title: &'static str,
    pub items: &'static [&'static str],
    /// ¿Muestra la hoja de novedades al actualizar?
    pub notify: bool,
}

pub const RELEASES: &[Release] = &[
    Release {
        version: "0.9.14",
        date: "11 de diciembre de 2026",
        title: "Buscador nuevo, mensajes de varias líneas y banner del servidor",
        items: &[
            "Buscador de mensajes: no distingue tildes ni mayúsculas, busca palabras sueltas y admite filtros (de:, en:, tiene:, menciona:, antes:, después:, durante: y fijado:). Resultados por páginas, con orden y las palabras resaltadas.",
            "Caja de texto de varias líneas: Enter envía y Shift+Enter baja de línea. La flecha ↑ edita tu último mensaje y Esc cancela.",
            "Bandeja de archivos: lo que adjuntas, arrastras o pegas espera arriba de la caja de texto; se puede quitar o marcar como spoiler.",
            "Banner, ícono y descripción del servidor en Ajustes del servidor → Vista general. Los grupos pueden tener foto, y su dueño puede quitar a alguien o pasarle el grupo.",
            "Silenciar canales, privados y servidores por un tiempo (15 minutos a 24 horas) e ignorar @everyone o las menciones de rol por servidor.",
            "Mensajes: marcar como no leído, copiar el enlace de un mensaje, #canales que se abren con un clic, listas numeradas, [texto](enlace) y texto pequeño con -#.",
            "Barra de mensajes nuevos al entrar a un chat, emojis usados hace poco y Alt+↑/↓ para cambiar de canal (con Shift, al siguiente sin leer; con Ctrl, de servidor).",
            "Amigos: panel Activo ahora con quién juega o está en una sala de voz. Los privados se pueden cerrar desde el clic derecho.",
            "Servidores: modo lento por canal, ceder el servidor a otro miembro, y los silencios y avisos se guardan en la cuenta (iguales en cualquier equipo).",
            "Animaciones en botones, menús, avisos, reacciones y ventanas, y botón para volver a lo más reciente del chat.",
        ],
        notify: true,
    },
    Release {
        version: "0.9.13",
        date: "11 de diciembre de 2026",
        title: "Notas de voz y spoilers",
        items: &[
            "Notas de voz: con la caja de texto vacía, el botón del micrófono graba y envía un audio (hasta 5 minutos) con filtro de ruido.",
            "Los audios del chat (notas de voz, mp3, wav y ogg) se reproducen dentro del mensaje.",
            "Spoilers: el texto entre ||barras dobles|| queda tapado hasta que le das clic, y no se ve en las notificaciones ni en las citas.",
            "La cancelación de eco ahora quita del micrófono todo lo que suena en el PC (videos, música, juegos), no solo las voces de la llamada.",
        ],
        notify: true,
    },
    Release {
        version: "0.9.12",
        date: "9 de diciembre de 2026",
        title: "Correcciones de audio",
        items: &[
            "Audífonos bluetooth: el modo manos libres ya no silencia el sonido de los demás programas.",
            "Recuperación automática cuando el dispositivo de salida deja de responder.",
            "Aviso en Voz y video cuando un dispositivo puede afectar la calidad del sonido.",
        ],
        notify: false,
    },
    Release {
        version: "0.9.11",
        date: "8 de diciembre de 2026",
        title: "Correcciones de audio",
        items: &[
            "El audio sigue al dispositivo de salida cuando se conecta, se desconecta o cambia en Windows durante una llamada.",
            "Los sonidos de notificación usan la salida elegida en Ajustes.",
        ],
        notify: false,
    },
    Release {
        version: "0.9.10",
        date: "6 de diciembre de 2026",
        title: "Cancelación de eco",
        items: &[
            "Cancelación de eco acústico: con altavoces, los demás participantes ya no escuchan su propia voz.",
            "Activada por defecto; se puede desactivar en Ajustes → Voz y video.",
        ],
        notify: true,
    },
    Release {
        version: "0.9.9",
        date: "4 de diciembre de 2026",
        title: "Ajustes de sonido",
        items: &["Volumen de los sonidos de los temas igualado al de las notificaciones."],
        notify: false,
    },
    Release {
        version: "0.9.8",
        date: "4 de diciembre de 2026",
        title: "Sonidos de tema y perfil en mensajes directos",
        items: &[
            "Los temas Pandemia, Bloques y Neón tropical tienen sonidos de notificación propios.",
            "Vista previa del sonido al elegir un tema en Apariencia.",
            "El panel lateral de los mensajes directos muestra el perfil completo: banner, descripción, pronombres, fecha de registro y servidores en común.",
        ],
        notify: true,
    },
    Release {
        version: "0.9.7",
        date: "4 de diciembre de 2026",
        title: "Temas animados",
        items: &[
            "Los temas cambian la interfaz completa: íconos, botones, fondo animado y tarjeta de perfil.",
            "Pandemia, Bloques, Neón tropical y Tormenta tienen animaciones y efectos propios.",
            "Indicador de estado temático bajo tu nombre.",
        ],
        notify: true,
    },
    Release {
        version: "0.9.6",
        date: "4 de diciembre de 2026",
        title: "Temas nuevos y mejor calidad de voz",
        items: &[
            "Nuevo tema Tormenta y tipografías propias para cada tema.",
            "Voz a 64 kbps con recuperación de paquetes perdidos.",
            "Control automático de volumen del micrófono (se puede desactivar en Voz y video).",
            "Mejor mezcla con varios participantes y remuestreo de mayor calidad.",
        ],
        notify: true,
    },
    Release {
        version: "0.9.5",
        date: "3 de diciembre de 2026",
        title: "Plantillas, temas y video más fluido",
        items: &[
            "Temas Neón tropical, Bloques y Pandemia, además de Oscuro, Claro y Negro.",
            "Plantillas al crear un servidor: Juegos, Amigos, Estudio, Club, Creadores y Comunidad.",
            "Clic en una respuesta para ir al mensaje original (también desde la búsqueda y los fijados).",
            "Menor retraso y mejor recuperación en video y pantalla compartida.",
            "Sección Novedades en Ajustes.",
        ],
        notify: true,
    },
    Release {
        version: "0.9.4",
        date: "3 de diciembre de 2026",
        title: "Ajustes nuevos",
        items: &[
            "Ajustes a pantalla completa: privacidad, dispositivos, accesibilidad, atajos, idioma y hora, modo streamer y juegos.",
            "Perfil completo: banner, color, pronombres, descripción y foto por servidor.",
            "Emojis de cualquier servidor en todos los chats y súper reacciones.",
            "Fotos de perfil animadas y colores de acento.",
            "Pantalla compartida hasta 1440p a 60 fps y mensajes de hasta 4000 caracteres.",
        ],
        notify: true,
    },
    Release {
        version: "0.9.3",
        date: "3 de diciembre de 2026",
        title: "Mejoras de la interfaz",
        items: &[
            "Barra de actualización en la parte superior de la ventana.",
            "Inicio con Windows (configurable en Ajustes → Sistema).",
            "Indicadores de voz y transmisión en la barra de servidores.",
        ],
        notify: true,
    },
    Release {
        version: "0.9.2",
        date: "3 de diciembre de 2026",
        title: "Llamadas privadas y mensajes sin leer",
        items: &[
            "Panel de llamada en mensajes directos y grupos, con tono de espera.",
            "Registro de llamadas en el chat: duración, perdidas y sin respuesta.",
            "Mensajes sin leer sincronizados entre dispositivos.",
            "Descripciones emergentes en los botones.",
        ],
        notify: true,
    },
    Release {
        version: "0.9",
        date: "2 de diciembre de 2026",
        title: "Aplicación de escritorio",
        items: &[
            "Ícono en la bandeja del sistema.",
            "Actualizaciones automáticas.",
            "Ctrl+K para saltar a cualquier canal, mensaje directo o amigo.",
            "Temas Oscuro, Claro y Negro, verificación en dos pasos y bloqueo de usuarios.",
        ],
        notify: true,
    },
    Release {
        version: "0.8",
        date: "2 de diciembre de 2026",
        title: "Voz avanzada",
        items: &[
            "Pulsar para hablar y sensibilidad del micrófono.",
            "Audio del sistema al compartir pantalla y mesa de sonidos.",
            "Actividad de juego en el perfil y grupos de hasta 10 personas.",
        ],
        notify: true,
    },
    Release {
        version: "0.7",
        date: "2 de diciembre de 2026",
        title: "Mensajes",
        items: &[
            "Hasta 10 archivos por mensaje, emojis personalizados y selector de emojis.",
            "Hilos, reenvío de mensajes y menciones a todos o a un rol.",
        ],
        notify: true,
    },
    Release {
        version: "0.6",
        date: "2 de diciembre de 2026",
        title: "Moderación",
        items: &[
            "Roles con permisos, apodos, expulsiones, baneos y aislamiento temporal.",
            "Categorías y canales privados por rol.",
        ],
        notify: true,
    },
    Release {
        version: "0.5",
        date: "1 de diciembre de 2026",
        title: "Archivos y notificaciones",
        items: &[
            "Archivos de hasta 4 GB, arrastrar y pegar.",
            "Notificaciones de Windows, contador en la barra de tareas y canales silenciados.",
            "Mensajes fijados, búsqueda y vistas previas de enlaces.",
        ],
        notify: true,
    },
    Release {
        version: "0.4",
        date: "1 de diciembre de 2026",
        title: "Amigos, mensajes directos y video",
        items: &[
            "Amigos, mensajes directos y llamadas.",
            "Editar, responder y reaccionar a mensajes.",
            "Cámara y pantalla compartida.",
        ],
        notify: true,
    },
    Release {
        version: "0.3",
        date: "1 de diciembre de 2026",
        title: "Voz",
        items: &["Canales de voz con supresión de ruido."],
        notify: true,
    },
];

/// La versión de esta app (la de Cargo.toml).
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// ¿Hay algo que contar desde la versión `seen`? Solo cuentan las versiones con
/// `notify`: las de correcciones se instalan sin interrumpir.
pub fn worth_showing(releases: &[Release], seen: &str) -> bool {
    releases.iter().take_while(|r| r.version != seen).any(|r| r.notify)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_release_is_this_version() {
        assert_eq!(RELEASES[0].version, CURRENT, "falta la nota de esta versión en changelog.rs");
        assert!(RELEASES.iter().all(|r| !r.items.is_empty()));
    }

    #[test]
    fn fix_releases_do_not_show_the_sheet() {
        assert!(!worth_showing(&RELEASES[2..], "0.9.10"), "0.9.11 y 0.9.12 son solo correcciones");
        assert!(worth_showing(RELEASES, "0.9.12"), "0.9.13 trae notas de voz");
        assert!(worth_showing(RELEASES, "0.9.13"), "0.9.14 trae el banner del servidor");
        assert!(worth_showing(RELEASES, "0.9.9"), "desde 0.9.9 hay cancelación de eco");
        assert!(!worth_showing(RELEASES, CURRENT));
    }
}
