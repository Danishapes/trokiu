//! Buscador de mensajes: lo que escribe la persona se separa en palabras y filtros.
//!
//! `hola de:nico en:general tiene:imagen antes:2026-12-01 "frase exacta"`
//!
//! Lo usan el servidor (para armar la consulta) y la app (para resaltar lo
//! encontrado y sugerir filtros). Las búsquedas no distinguen tildes ni mayúsculas.

/// Algo que el mensaje debe tener.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Has {
    Link,
    File,
    Image,
    Video,
    Audio,
    Embed,
}

/// Un día escrito por la persona (se pasa a milisegundos con su zona horaria).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Day {
    Date(i32, u32, u32),
    /// Día y mes del año en curso.
    DayMonth(u32, u32),
    Today,
    Yesterday,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    pub text: String,
    /// Entre comillas: frase exacta (si no, también vale el comienzo de una palabra).
    pub phrase: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Query {
    pub terms: Vec<Term>,
    pub from: Vec<String>,
    pub channels: Vec<String>,
    pub has: Vec<Has>,
    pub mentions: Vec<String>,
    pub before: Option<Day>,
    pub after: Option<Day>,
    pub during: Option<Day>,
    pub pinned: bool,
}

/// Filtros para la lista de ayuda: (lo que se escribe, para qué sirve).
pub const FILTERS: &[(&str, &str)] = &[
    ("de:", "Mensajes de una persona"),
    ("en:", "Mensajes en un canal"),
    ("tiene:", "enlace, archivo, imagen, video, audio o vista previa"),
    ("menciona:", "Mensajes que mencionan a alguien"),
    ("antes:", "Antes de un día (2026-12-31, 31/12, hoy, ayer)"),
    ("después:", "Después de un día"),
    ("durante:", "En un día concreto"),
    ("fijado:", "Solo mensajes fijados (fijado:sí)"),
];

/// Minúsculas y sin tildes, para comparar como lo hace el índice del servidor.
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// Separa el texto en trozos; las comillas agrupan (también después de `clave:`).
fn tokens(input: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut in_quotes = false;
    for c in input.chars() {
        match c {
            '"' | '“' | '”' => {
                if in_quotes {
                    in_quotes = false;
                    out.push((std::mem::take(&mut cur), true));
                    quoted = false;
                } else {
                    in_quotes = true;
                    quoted = true;
                }
            }
            c if c.is_whitespace() && !in_quotes => {
                if !cur.is_empty() {
                    out.push((std::mem::take(&mut cur), quoted));
                }
                quoted = false;
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push((cur, quoted));
    }
    out
}

fn has_of(v: &str) -> Option<Has> {
    Some(match fold(v).as_str() {
        "enlace" | "enlaces" | "link" | "links" | "url" => Has::Link,
        "archivo" | "archivos" | "file" | "files" | "adjunto" => Has::File,
        "imagen" | "imagenes" | "image" | "images" | "foto" | "fotos" => Has::Image,
        "video" | "videos" => Has::Video,
        "audio" | "audios" | "sonido" | "sound" | "nota" | "voz" => Has::Audio,
        "vista" | "embed" | "preview" | "vista previa" => Has::Embed,
        _ => return None,
    })
}

/// `2026-12-31`, `31/12/2026`, `31-12-2026`, `31/12`, `hoy`, `ayer`.
pub fn day(v: &str) -> Option<Day> {
    let v = fold(v.trim());
    match v.as_str() {
        "hoy" | "today" => return Some(Day::Today),
        "ayer" | "yesterday" => return Some(Day::Yesterday),
        _ => {}
    }
    let parts: Vec<&str> = v.split(['-', '/', '.']).collect();
    let num = |s: &str| s.parse::<u32>().ok();
    let ok = |d: u32, m: u32| (1..=31).contains(&d) && (1..=12).contains(&m);
    match parts.as_slice() {
        [y, m, d] if y.len() == 4 => {
            let (y, m, d) = (num(y)?, num(m)?, num(d)?);
            ok(d, m).then_some(Day::Date(y as i32, m, d))
        }
        [d, m, y] if y.len() == 4 => {
            let (y, m, d) = (num(y)?, num(m)?, num(d)?);
            ok(d, m).then_some(Day::Date(y as i32, m, d))
        }
        [d, m] => {
            let (d, m) = (num(d)?, num(m)?);
            ok(d, m).then_some(Day::DayMonth(d, m))
        }
        _ => None,
    }
}

fn clean_name(v: &str) -> String {
    fold(v.trim_start_matches(['@', '#']))
}

pub fn parse(input: &str) -> Query {
    let mut q = Query::default();
    for (tok, quoted) in tokens(input) {
        // clave:valor (la clave nunca va entre comillas)
        let split = (!quoted || tok.contains(':')).then(|| tok.split_once(':')).flatten();
        if let Some((key, val)) = split {
            let val = val.trim();
            let done = !val.is_empty()
                && match fold(key).as_str() {
                    "de" | "from" => {
                        q.from.push(clean_name(val));
                        true
                    }
                    "en" | "in" => {
                        q.channels.push(clean_name(val));
                        true
                    }
                    "tiene" | "has" => has_of(val).map(|h| q.has.push(h)).is_some(),
                    "menciona" | "mentions" => {
                        q.mentions.push(clean_name(val));
                        true
                    }
                    "antes" | "before" => day(val).map(|d| q.before = Some(d)).is_some(),
                    "despues" | "after" => day(val).map(|d| q.after = Some(d)).is_some(),
                    "durante" | "during" | "el" | "on" => day(val).map(|d| q.during = Some(d)).is_some(),
                    "fijado" | "fijados" | "pinned" => {
                        q.pinned = matches!(fold(val).as_str(), "si" | "true" | "yes" | "1");
                        true
                    }
                    _ => false,
                };
            if done {
                continue;
            }
        }
        let text = tok.trim().to_owned();
        if !text.is_empty() {
            q.terms.push(Term { text, phrase: quoted });
        }
    }
    q
}

impl Query {
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
            && self.from.is_empty()
            && self.channels.is_empty()
            && self.has.is_empty()
            && self.mentions.is_empty()
            && self.before.is_none()
            && self.after.is_none()
            && self.during.is_none()
            && !self.pinned
    }

    /// Expresión para el índice de texto (FTS5): todas las palabras, cada una
    /// también como comienzo de palabra. None si no hay palabras indexables.
    pub fn fts(&self) -> Option<String> {
        let parts: Vec<String> = self
            .terms
            .iter()
            .filter(|t| t.text.chars().any(char::is_alphanumeric))
            .map(|t| {
                let esc = t.text.replace('"', "\"\"");
                if t.phrase { format!("\"{esc}\"") } else { format!("\"{esc}\"*") }
            })
            .collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    }

    /// Palabras sin letras ni números (p. ej. `:)`): se buscan tal cual.
    pub fn literal_terms(&self) -> impl Iterator<Item = &str> {
        self.terms.iter().filter(|t| !t.text.chars().any(char::is_alphanumeric)).map(|t| t.text.as_str())
    }

    /// ¿Esta palabra del mensaje es parte de lo buscado? (para resaltarla)
    pub fn hits(&self, word: &str) -> bool {
        let w = fold(word.trim_matches(|c: char| !c.is_alphanumeric()));
        if w.is_empty() {
            return false;
        }
        self.terms.iter().any(|t| {
            let t = fold(&t.text);
            if t.contains(' ') {
                t.split_whitespace().any(|p| p.trim_matches(|c: char| !c.is_alphanumeric()) == w)
            } else {
                w.starts_with(t.trim_matches(|c: char| !c.is_alphanumeric()))
            }
        })
    }
}

/// Días desde 1970-01-01 (calendario gregoriano).
pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Año, mes y día de un número de días desde 1970-01-01.
pub fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((if m <= 2 { y + 1 } else { y }) as i32, m, d)
}

const DAY_MS: i64 = 86_400_000;

/// Milisegundos (UTC) en que empieza ese día en la zona de la persona.
/// `tz_min` = minutos que su hora local va por delante de UTC (Venezuela: -240).
pub fn day_start_ms(day: Day, now_ms: i64, tz_min: i32) -> i64 {
    let tz = tz_min as i64 * 60_000;
    let today = (now_ms + tz).div_euclid(DAY_MS);
    let days = match day {
        Day::Today => today,
        Day::Yesterday => today - 1,
        Day::Date(y, m, d) => days_from_civil(y, m, d),
        Day::DayMonth(d, m) => days_from_civil(civil_from_days(today).0, m, d),
    };
    days * DAY_MS - tz
}

/// Final (exclusivo) de ese día.
pub fn day_end_ms(day: Day, now_ms: i64, tz_min: i32) -> i64 {
    day_start_ms(day, now_ms, tz_min) + DAY_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_filters_and_phrases() {
        let q = parse(r#"Canción de:@Nico en:#general tiene:imagen "el hermano" fijado:sí"#);
        assert_eq!(q.terms, vec![Term { text: "Canción".into(), phrase: false }, Term { text: "el hermano".into(), phrase: true }]);
        assert_eq!(q.from, vec!["nico"]);
        assert_eq!(q.channels, vec!["general"]);
        assert_eq!(q.has, vec![Has::Image]);
        assert!(q.pinned);
        assert_eq!(q.fts().unwrap(), r#""Canción"* "el hermano""#);
    }

    #[test]
    fn unknown_keys_and_bad_values_stay_as_words() {
        let q = parse("hora:10 tiene:nada después:");
        assert_eq!(q.terms.len(), 3);
        assert!(q.has.is_empty());
    }

    #[test]
    fn days() {
        assert_eq!(day("2026-12-31"), Some(Day::Date(2026, 12, 31)));
        assert_eq!(day("31/12/2026"), Some(Day::Date(2026, 12, 31)));
        assert_eq!(day("5/1"), Some(Day::DayMonth(5, 1)));
        assert_eq!(day("Hoy"), Some(Day::Today));
        assert_eq!(day("40/1"), None);
        let q = parse("antes:2026-12-01 después:ayer durante:hoy");
        assert_eq!(q.before, Some(Day::Date(2026, 12, 1)));
        assert_eq!(q.after, Some(Day::Yesterday));
        assert_eq!(q.during, Some(Day::Today));
    }

    #[test]
    fn calendar_round_trip_and_time_zones() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(days_from_civil(2026, 12, 11)), (2026, 12, 11));
        assert_eq!(civil_from_days(days_from_civil(2024, 2, 29)), (2024, 2, 29));
        // 11/12/2026 a las 23:00 en Venezuela = 12/12 03:00 UTC: "hoy" sigue siendo el 11
        let now = days_from_civil(2026, 12, 12) * DAY_MS + 3 * 3_600_000;
        let start = day_start_ms(Day::Today, now, -240);
        assert_eq!(start, days_from_civil(2026, 12, 11) * DAY_MS + 4 * 3_600_000);
        assert_eq!(day_end_ms(Day::Today, now, -240) - start, DAY_MS);
    }

    #[test]
    fn highlight_ignores_accents_and_matches_starts() {
        let q = parse("cancion herm");
        assert!(q.hits("Canción,"));
        assert!(q.hits("hermano"));
        assert!(!q.hits("ahermano"));
        assert_eq!(fold("ÑANDÚ"), "nandu");
    }
}
