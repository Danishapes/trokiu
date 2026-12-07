//! Plantillas para crear un servidor: categorías y canales ya armados.
//! El servidor las usa al crear; la app muestra la lista para elegir.

use crate::ChannelKind::{self, Text, Voice};

/// Una categoría: nombre y sus canales (nombre, tipo).
pub type TemplateCategory = (&'static str, &'static [(&'static str, ChannelKind)]);

pub struct GuildTemplate {
    /// Lo que viaja en `CreateGuild { template }`.
    pub key: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub categories: &'static [TemplateCategory],
}

pub const TEMPLATES: &[GuildTemplate] = &[
    GuildTemplate {
        key: "",
        name: "Crear el mío",
        desc: "Empieza con un canal de texto y uno de voz.",
        categories: &[("Canales de texto", &[("general", Text)]), ("Canales de voz", &[("Sala de voz", Voice)])],
    },
    GuildTemplate {
        key: "gaming",
        name: "Juegos",
        desc: "Para jugar en grupo: buscar partida, clips y salas por equipo.",
        categories: &[
            ("Información", &[("bienvenida", Text), ("anuncios", Text)]),
            ("Chat", &[("general", Text), ("clips-y-capturas", Text), ("buscar-partida", Text)]),
            ("Voz", &[("Sala general", Voice), ("Partida 1", Voice), ("Partida 2", Voice)]),
        ],
    },
    GuildTemplate {
        key: "friends",
        name: "Amigos",
        desc: "Un lugar para tu grupo: memes, planes y llamadas.",
        categories: &[
            ("Canales de texto", &[("general", Text), ("memes", Text), ("planes", Text)]),
            ("Canales de voz", &[("Sala general", Voice), ("Jugando", Voice)]),
        ],
    },
    GuildTemplate {
        key: "study",
        name: "Grupo de estudio",
        desc: "Apuntes, dudas y salas para estudiar juntos.",
        categories: &[
            ("Información", &[("bienvenida", Text), ("anuncios", Text)]),
            ("Estudio", &[("general", Text), ("apuntes", Text), ("dudas", Text), ("recursos", Text)]),
            ("Salas", &[("Sala de estudio", Voice), ("Biblioteca", Voice)]),
        ],
    },
    GuildTemplate {
        key: "club",
        name: "Club",
        desc: "Para un club o equipo: eventos, ideas y reuniones.",
        categories: &[
            ("Información", &[("bienvenida", Text), ("anuncios", Text), ("eventos", Text)]),
            ("Chat", &[("general", Text), ("ideas", Text), ("fuera-de-tema", Text)]),
            ("Voz", &[("Reuniones", Voice), ("Charla", Voice)]),
        ],
    },
    GuildTemplate {
        key: "creators",
        name: "Artistas y creadores",
        desc: "Comparte lo que haces y recibe opiniones.",
        categories: &[
            ("Información", &[("bienvenida", Text), ("anuncios", Text)]),
            ("Creaciones", &[("general", Text), ("mis-creaciones", Text), ("inspiración", Text), ("opiniones", Text)]),
            ("Voz", &[("Creando en vivo", Voice), ("Charla", Voice)]),
        ],
    },
    GuildTemplate {
        key: "community",
        name: "Comunidad",
        desc: "Para tu barrio, ciudad o comunidad: reglas, ayuda y eventos.",
        categories: &[
            ("Información", &[("bienvenida", Text), ("reglas", Text), ("anuncios", Text)]),
            ("Comunidad", &[("general", Text), ("eventos", Text), ("ayuda", Text)]),
            ("Voz", &[("Sala general", Voice)]),
        ],
    },
];

/// La plantilla con esa clave (si no existe, la vacía).
pub fn template(key: &str) -> &'static GuildTemplate {
    TEMPLATES.iter().find(|t| t.key == key).unwrap_or(&TEMPLATES[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_have_valid_names() {
        for t in TEMPLATES {
            assert!(!t.categories.is_empty(), "{}", t.name);
            for (cat, chans) in t.categories {
                assert!(!cat.is_empty() && !chans.is_empty(), "{}", t.name);
                for (name, kind) in *chans {
                    let clean = match kind {
                        Voice => crate::clean_voice_name(name),
                        _ => crate::clean_channel_name(name),
                    };
                    assert_eq!(clean.as_deref(), Ok(*name), "{} / {name}", t.name);
                }
            }
        }
        assert_eq!(template("nada").key, "");
        assert_eq!(template("gaming").name, "Juegos");
    }
}
