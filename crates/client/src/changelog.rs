//! Lo nuevo de cada versión: Ajustes → Novedades, y la hoja que sale una vez
//! después de actualizar. La primera es la versión actual.

pub struct Release {
    pub version: &'static str,
    pub date: &'static str,
    pub title: &'static str,
    pub items: &'static [&'static str],
}

pub const RELEASES: &[Release] = &[
    Release {
        version: "0.9.11",
        date: "8 de diciembre de 2026",
        title: "El sonido sale por donde debe",
        items: &[
            "Si tu corneta o audífonos bluetooth se desconectan y vuelven, Trokiu vuelve a sonar por ellos solo, sin salir de la llamada.",
            "Lo mismo si cambias la salida de Windows en plena llamada.",
            "Los avisos, el timbre y los sonidos de entrar y salir ahora suenan por la salida que elegiste en Ajustes, no siempre por la de Windows.",
        ],
    },
    Release {
        version: "0.9.10",
        date: "6 de diciembre de 2026",
        title: "Cancelación de eco",
        items: &[
            "Si usas parlantes en vez de audífonos, los demás ya no escuchan su propia voz desde tu micrófono.",
            "Viene encendida; se puede apagar en Ajustes, Voz y video.",
        ],
    },
    Release {
        version: "0.9.9",
        date: "4 de diciembre de 2026",
        title: "Sonidos más suaves",
        items: &[
            "Tormenta vuelve a los sonidos de siempre.",
            "Los sonidos de Pandemia, Bloques y Neón tropical ahora suenan al mismo volumen que los avisos normales.",
        ],
    },
    Release {
        version: "0.9.8",
        date: "4 de diciembre de 2026",
        title: "Sonidos de cada tema y el perfil en los privados",
        items: &[
            "Cada tema de juego suena distinto: máquina de escribir y latidos en Pandemia, 8 bits en Bloques, sintetizador de los 80 en Neón tropical.",
            "Al elegir un tema en Apariencia escuchas cómo suena.",
            "El panel de la derecha de los privados muestra el perfil completo: banner, sobre mí, pronombres, desde cuándo y servidores en común, con los efectos del tema.",
        ],
    },
    Release {
        version: "0.9.7",
        date: "4 de diciembre de 2026",
        title: "Temas de juego que cambian toda la app",
        items: &[
            "Pandemia: sangre que gotea, manchas, luz que falla, monitor de latidos con tu estado y un zombi que pasa de vez en cuando.",
            "Bloques: íconos pixelados, botones con relieve, nubes y cubos que se mueven, orbes de experiencia, un slime saltarín, corazones y nivel.",
            "Neón tropical: atardecer, palmeras, cuadrícula de neón que avanza y letreros que parpadean.",
            "Tormenta: nubes y anillo que se cierra, rayos, destellos de botín, barras de vida y escudo, y rareza en tu tarjeta (de Común a Legendario).",
            "La tarjeta de perfil cambia con cada tema: marcos, brillos y efectos animados.",
        ],
    },
    Release {
        version: "0.9.6",
        date: "4 de diciembre de 2026",
        title: "Temas de juegos y voz más clara",
        items: &[
            "Temas que cambian todo: letras, esquinas y un dibujo de fondo propio. Bloques (estilo Minecraft), Neón tropical (estilo GTA 6), Pandemia (estilo Resident Evil) y el nuevo Tormenta (estilo Fortnite).",
            "Tu voz sale con el doble de calidad (64 kbps).",
            "Si se pierde un pedacito de audio en el camino, ahora se recupera en vez de cortarse.",
            "Ya no se come el comienzo de las palabras al empezar a hablar.",
            "Volumen automático: los micrófonos bajitos se oyen igual que los demás (se apaga en Voz y video).",
            "Cuando hablan varios a la vez ya no se distorsiona, y los audífonos que no van a 48 kHz suenan más limpios.",
        ],
    },
    Release {
        version: "0.9.5",
        date: "3 de diciembre de 2026",
        title: "Temas nuevos, plantillas y video más fluido",
        items: &[
            "Temas completos: Neón tropical, Bloques y Pandemia, además de Oscuro, Claro y Negro.",
            "Plantillas al crear un servidor: Juegos, Amigos, Estudio, Club, Creadores y Comunidad.",
            "Clic en la cita de una respuesta para ir al mensaje original (también desde la búsqueda y los fijados).",
            "El video y la pantalla compartida ya no se atrasan y se ven mejor cuando se pierde algún paquete.",
            "Novedades: esta lista, en Ajustes, y una hoja como esta cada vez que Trokiu se actualiza.",
        ],
    },
    Release {
        version: "0.9.4",
        date: "3 de diciembre de 2026",
        title: "Ajustes nuevos y todo incluido",
        items: &[
            "Ajustes a pantalla completa: privacidad, dispositivos, accesibilidad, atajos, idioma y hora, modo streamer y juegos.",
            "Perfil completo: banner, color, pronombres, sobre mí y una foto distinta en cada servidor.",
            "Emojis de cualquiera de tus servidores en todos los chats y súper reacciones.",
            "Fotos de perfil animadas, 10 colores para la app y el ícono a juego.",
            "Pantalla compartida hasta 1440p a 60 fps y mensajes de hasta 4000 caracteres.",
        ],
    },
    Release {
        version: "0.9.3",
        date: "3 de diciembre de 2026",
        title: "Detalles",
        items: &[
            "El aviso de versión nueva es una barra arriba de la ventana.",
            "Trokiu se abre al prender la PC (lo puedes apagar en Ajustes → Sistema).",
            "En la barra de servidores se ve si hay gente en voz o alguien transmitiendo.",
        ],
    },
    Release {
        version: "0.9.2",
        date: "3 de diciembre de 2026",
        title: "Llamadas por privado y mensajes sin leer",
        items: &[
            "Las llamadas por privado y en grupo salen arriba del chat, con tono mientras esperas.",
            "Avisos de llamada en el chat: cuánto duró, perdida o sin respuesta.",
            "Los mensajes sin leer se guardan en el servidor: los ves igual en cualquier equipo.",
            "Ayuda al pasar el ratón por los botones.",
        ],
    },
    Release {
        version: "0.9",
        date: "2 de diciembre de 2026",
        title: "La app",
        items: &[
            "Ícono junto al reloj y Trokiu sigue abierto al cerrar la ventana.",
            "Se actualiza sola.",
            "Ctrl+K para saltar a cualquier canal, privado o amigo.",
            "Temas Oscuro, Claro y Negro; verificación en 2 pasos; bloquear personas.",
        ],
    },
    Release {
        version: "0.8",
        date: "2 de diciembre de 2026",
        title: "Voz de verdad",
        items: &[
            "Pulsar para hablar y sensibilidad del micrófono.",
            "Sonido de la PC al compartir pantalla y mesa de sonidos.",
            "\"Jugando a…\" en tu perfil y grupos de hasta 10 personas.",
        ],
    },
    Release {
        version: "0.7",
        date: "2 de diciembre de 2026",
        title: "Mensajes",
        items: &[
            "Hasta 10 archivos por mensaje, emojis propios de cada servidor y selector de emojis.",
            "Hilos, reenviar mensajes y menciones a todos o a un rol.",
        ],
    },
    Release {
        version: "0.6",
        date: "2 de diciembre de 2026",
        title: "Moderación",
        items: &[
            "Roles con permisos, apodos, expulsar, banear y aislar.",
            "Categorías y canales privados por rol.",
        ],
    },
    Release {
        version: "0.5",
        date: "1 de diciembre de 2026",
        title: "Archivos y avisos",
        items: &[
            "Archivos de hasta 4 GB, arrastrar y pegar.",
            "Avisos de Windows, número de mensajes en la barra de tareas y silenciar canales.",
            "Fijar mensajes, buscar y vistas previas de enlaces.",
        ],
    },
    Release {
        version: "0.4",
        date: "1 de diciembre de 2026",
        title: "Amigos, privados y video",
        items: &[
            "Amigos, mensajes privados y llamadas.",
            "Editar, responder y reaccionar a mensajes.",
            "Cámara y compartir pantalla.",
        ],
    },
    Release {
        version: "0.3",
        date: "1 de diciembre de 2026",
        title: "Voz",
        items: &["Canales de voz con filtro de ruido."],
    },
];

/// La versión de esta app (la de Cargo.toml).
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_release_is_this_version() {
        assert_eq!(RELEASES[0].version, CURRENT, "falta la nota de esta versión en changelog.rs");
        assert!(RELEASES.iter().all(|r| !r.items.is_empty()));
    }
}
