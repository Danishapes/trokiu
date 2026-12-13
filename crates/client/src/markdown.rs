//! Formato de los mensajes (negrita, cursiva, código, enlaces…). El renderizador por software de
//! Slint no pinta texto con estilos, así que lo armamos nosotros: cada renglón
//! se parte en "trocitos" (palabras) con su estilo, y la interfaz los acomoda
//! con un FlexboxLayout que salta de línea solo.
//!
//! **negrita**, *cursiva* / _cursiva_, __subrayado__, ~~tachado~~, `código`, ||spoiler||,
//! ```bloques```, > citas, # títulos, enlaces, @menciones y :emojis: (en imagen).

use trokiu_proto as proto;

/// Un trocito de texto con su estilo.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub code: bool,
    /// Tapado hasta que le den clic (`||texto||`).
    pub spoiler: bool,
    pub mention: bool,
    pub link: String,
    /// Emoji: nombre incluido ("fire") o del servidor ("c:12").
    pub emoji: Option<String>,
    /// Lleva un espacio después (Slint no mide los espacios del final).
    pub space: bool,
}

/// 0 texto · 1 código · 2 cita · 3 título grande · 4 título · 5 renglón vacío · 6 texto pequeño (-#)
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub kind: i32,
    pub runs: Vec<Run>,
    pub plain: String,
    /// Sin ningún formato: se muestra como texto seleccionable normal.
    pub simple: bool,
}

pub struct Ctx<'a> {
    /// Nombres que se resaltan como mención (sin la @).
    pub mentions: &'a [String],
    /// Nombre de un emoji del servidor → su clave ("c:12").
    pub custom: &'a dyn Fn(&str) -> Option<String>,
    /// Canales de texto del servidor (nombre, id) para los #canal.
    pub channels: &'a [(String, i64)],
}

/// Comienzo de los enlaces a mensajes: `trokiu://mensaje/<canal>/<mensaje>`.
pub const MSG_LINK: &str = "trokiu://mensaje/";

/// Enlace a un canal (lo que se ve como #canal).
pub const CHANNEL_LINK: &str = "trokiu://canal/";

/// Canal y mensaje de un enlace a mensaje.
pub fn parse_msg_link(url: &str) -> Option<(i64, i64)> {
    let (c, m) = url.strip_prefix(MSG_LINK)?.split_once('/')?;
    Some((c.parse().ok()?, m.trim_end_matches('/').parse().ok()?))
}

pub fn blocks(content: &str, ctx: &Ctx) -> Vec<Block> {
    let mut out = Vec::new();
    let mut out_number: Option<u32> = None;
    let mut code: Option<Vec<&str>> = None;
    let code_block = |text: String| Block { kind: 1, runs: Vec::new(), plain: text, simple: true };
    for line in content.lines() {
        let t = line.trim_end();
        if let Some(buf) = code.as_mut() {
            if t.trim_start().starts_with("```") {
                out.push(code_block(buf.join("\n")));
                code = None;
            } else {
                buf.push(line);
            }
            continue;
        }
        if let Some(rest) = t.trim_start().strip_prefix("```") {
            match rest.strip_suffix("```") {
                Some(inner) => out.push(code_block(inner.to_owned())),
                // La primera línea puede traer el lenguaje (```rust): se ignora
                None => code = Some(Vec::new()),
            }
            continue;
        }
        if t.trim().is_empty() {
            if !out.is_empty() {
                out.push(Block { kind: 5, runs: Vec::new(), plain: String::new(), simple: true });
            }
            continue;
        }
        let (kind, body) = if let Some(r) = t.strip_prefix("> ") {
            (2, r)
        } else if let Some(r) = t.strip_prefix("# ") {
            (3, r)
        } else if let Some(r) = t.strip_prefix("## ").or_else(|| t.strip_prefix("### ")) {
            (4, r)
        } else if let Some(r) = t.strip_prefix("-# ") {
            (6, r) // texto pequeño
        } else if let Some(r) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
            (0, r) // viñeta: se agrega abajo
        } else if let Some((n, r)) = numbered(t) {
            out_number = Some(n);
            (0, r)
        } else {
            (0, t)
        };
        let number = out_number.take();
        let bullet = kind == 0 && body.len() != t.len();
        let mut runs = inline(body, ctx);
        if bullet {
            let mark = match number {
                Some(n) => format!("{n}.  "),
                None => "•  ".into(),
            };
            runs.insert(0, Run { text: mark, ..Default::default() });
        }
        let simple = !bullet && runs.iter().all(|r| *r == Run { text: r.text.clone(), ..Default::default() });
        out.push(Block { kind, plain: body.to_owned(), runs: split_words(runs), simple });
    }
    if let Some(buf) = code {
        out.push(code_block(buf.join("\n")));
    }
    while out.last().is_some_and(|b| b.kind == 5) {
        out.pop();
    }
    out
}

/// `[texto](https://url)` al principio: (texto, url, bytes que ocupa).
fn masked_link(s: &str) -> Option<(&str, &str, usize)> {
    let inner = s.strip_prefix('[')?;
    let close = inner.find("](")?;
    let label = &inner[..close];
    let after = &inner[close + 2..];
    let end = after.find(')')?;
    let url = &after[..end];
    let ok_url = (url.starts_with("https://") || url.starts_with("http://")) && !url.contains(char::is_whitespace);
    if label.trim().is_empty() || label.contains('[') || !ok_url {
        return None;
    }
    Some((label, url, 1 + close + 2 + end + 1))
}

/// "3. texto" o "3) texto": (número, texto).
fn numbered(t: &str) -> Option<(u32, &str)> {
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 || digits > 3 {
        return None;
    }
    let rest = t[digits..].strip_prefix(". ").or_else(|| t[digits..].strip_prefix(") "))?;
    Some((t[..digits].parse().ok()?, rest))
}

/// Marcas de formato con pareja dentro de un renglón.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Bold,
    Under,
    Strike,
    Italic,
    Spoiler,
}

fn mark_at(chars: &[char], i: usize) -> Option<(Mark, usize)> {
    let c = chars[i];
    let next = chars.get(i + 1).copied();
    match (c, next) {
        ('|', Some('|')) => Some((Mark::Spoiler, 2)),
        ('*', Some('*')) => Some((Mark::Bold, 2)),
        ('_', Some('_')) => Some((Mark::Under, 2)),
        ('~', Some('~')) => Some((Mark::Strike, 2)),
        ('*', _) => Some((Mark::Italic, 1)),
        ('_', _) => {
            // _cursiva_ solo al borde de una palabra (snake_case no cuenta)
            let prev = i.checked_sub(1).map(|p| chars[p]);
            let edge = !prev.is_some_and(|p| p.is_alphanumeric()) || !next.is_some_and(|n| n.is_alphanumeric());
            edge.then_some((Mark::Italic, 1))
        }
        _ => None,
    }
}

/// Formato dentro de un renglón → trocitos con estilo.
fn inline(text: &str, ctx: &Ctx) -> Vec<Run> {
    let chars: Vec<char> = text.chars().collect();
    // 1) Qué marcas tienen pareja (las sueltas se muestran tal cual)
    let mut paired = vec![false; chars.len()];
    let mut open: Vec<(Mark, usize)> = Vec::new();
    let mut i = 0;
    let mut in_code = false;
    while i < chars.len() {
        if chars[i] == '`' {
            in_code = !in_code;
            i += 1;
            continue;
        }
        if in_code {
            i += 1;
            continue;
        }
        if let Some((m, len)) = mark_at(&chars, i) {
            if let Some(p) = open.iter().rposition(|(om, _)| *om == m) {
                let (_, start) = open.remove(p);
                paired[start] = true;
                paired[i] = true;
            } else {
                open.push((m, i));
            }
            i += len;
            continue;
        }
        i += 1;
    }
    let code_pairs = chars.iter().filter(|c| **c == '`').count() / 2 * 2;

    // 2) Recorrer y armar trocitos
    let mut runs: Vec<Run> = Vec::new();
    let mut cur = Run::default();
    let (mut bold, mut italic, mut under, mut strike, mut code, mut spoiler) = (false, false, false, false, false, false);
    let mut ticks_seen = 0;
    let flush = |runs: &mut Vec<Run>, cur: &mut Run| {
        if !cur.text.is_empty() {
            runs.push(std::mem::take(cur));
        }
    };
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '`' && ticks_seen < code_pairs {
            ticks_seen += 1;
            flush(&mut runs, &mut cur);
            code = !code;
            i += 1;
            continue;
        }
        if !code && paired[i] {
            if let Some((m, len)) = mark_at(&chars, i) {
                flush(&mut runs, &mut cur);
                match m {
                    Mark::Bold => bold = !bold,
                    Mark::Under => under = !under,
                    Mark::Strike => strike = !strike,
                    Mark::Italic => italic = !italic,
                    Mark::Spoiler => spoiler = !spoiler,
                }
                i += len;
                continue;
            }
        }
        if cur.text.is_empty() {
            cur = Run { bold, italic, underline: under, strike, code, spoiler, ..Default::default() };
        }
        cur.text.push(c);
        i += 1;
    }
    flush(&mut runs, &mut cur);

    // 3) Dentro del texto normal: enlaces, menciones y emojis
    runs.into_iter().flat_map(|r| if r.code { vec![r] } else { special(r, ctx) }).collect()
}

/// Separa enlaces, @menciones y :emojis: de un trocito de texto.
fn special(r: Run, ctx: &Ctx) -> Vec<Run> {
    let style = |text: String| Run { text, emoji: None, link: String::new(), mention: false, ..r.clone() };
    let mut out: Vec<Run> = Vec::new();
    let mut buf = String::new();
    let lower = r.text.to_lowercase();
    let same_len = lower.len() == r.text.len();
    let t = r.text.as_str();
    let mut i = 0;
    while i < t.len() {
        let rest = &t[i..];
        let at_word_start = i == 0 || t[..i].ends_with(char::is_whitespace);
        // [texto](https://…): enlace con nombre
        if let Some((label, url, len)) = masked_link(rest) {
            if !buf.is_empty() {
                out.push(style(std::mem::take(&mut buf)));
            }
            out.push(Run { link: url.to_owned(), ..style(label.to_owned()) });
            i += len;
            continue;
        }
        // Enlace
        if at_word_start && (rest.starts_with("https://") || rest.starts_with("http://") || rest.starts_with(MSG_LINK)) {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let url = rest[..end].trim_end_matches(|c: char| matches!(c, ')' | ']' | '>' | ',' | '.' | '!' | '?' | '"' | '\''));
            if url.len() > 10 {
                if !buf.is_empty() {
                    out.push(style(std::mem::take(&mut buf)));
                }
                // Enlace a un mensaje de Trokiu: se muestra corto
                let shown = if url.starts_with(MSG_LINK) { "mensaje enlazado ↗".to_owned() } else { url.to_owned() };
                out.push(Run { link: url.to_owned(), ..style(shown) });
                i += url.len();
                continue;
            }
        }
        // @mención (el nombre más largo que calce)
        if rest.starts_with('@') && same_len {
            let lrest = &lower[i + 1..];
            let best = ctx
                .mentions
                .iter()
                .filter(|n| {
                    let n = n.to_lowercase();
                    lrest.starts_with(&n)
                        && !lrest[n.len()..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.')
                })
                .max_by_key(|n| n.len());
            if let Some(n) = best {
                if !buf.is_empty() {
                    out.push(style(std::mem::take(&mut buf)));
                }
                let end = i + 1 + n.len();
                out.push(Run { mention: true, ..style(t[i..end].to_owned()) });
                i = end;
                continue;
            }
        }
        // #canal (el nombre más largo que calce): se abre con un clic
        if rest.starts_with('#') && at_word_start && same_len {
            let lrest = &lower[i + 1..];
            let best = ctx
                .channels
                .iter()
                .filter(|(n, _)| lrest.starts_with(n.as_str()) && !lrest[n.len()..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '-' || c == '_'))
                .max_by_key(|(n, _)| n.len());
            if let Some((n, id)) = best {
                if !buf.is_empty() {
                    out.push(style(std::mem::take(&mut buf)));
                }
                let end = i + 1 + n.len();
                out.push(Run { mention: true, link: format!("{CHANNEL_LINK}{id}"), ..style(t[i..end].to_owned()) });
                i = end;
                continue;
            }
        }
        // <:emoji:id> (de cualquier servidor)
        if let Some((_, id, len)) = proto::parse_emoji_tag(rest) {
            if !buf.is_empty() {
                out.push(style(std::mem::take(&mut buf)));
            }
            out.push(Run { emoji: Some(format!("c:{id}")), ..style(String::new()) });
            i += len;
            continue;
        }
        // :emoji:
        if let Some(inner) = rest.strip_prefix(':') {
            if let Some(end) = inner.find(':') {
                let name = &inner[..end];
                if end >= 2 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    let key = if proto::emoji_index(name).is_some() { Some(name.to_owned()) } else { (ctx.custom)(name) };
                    if let Some(key) = key {
                        if !buf.is_empty() {
                            out.push(style(std::mem::take(&mut buf)));
                        }
                        out.push(Run { emoji: Some(key), ..style(String::new()) });
                        i += end + 2;
                        continue;
                    }
                }
            }
        }
        let ch = rest.chars().next().unwrap();
        buf.push(ch);
        i += ch.len_utf8();
    }
    if !buf.is_empty() {
        out.push(style(buf));
    }
    out
}

/// Cada palabra es un trocito aparte (así el renglón puede saltar entre palabras).
/// Las palabras larguísimas (enlaces) se cortan en pedazos.
fn split_words(runs: Vec<Run>) -> Vec<Run> {
    const MAX: usize = 26;
    let mut out = Vec::new();
    for r in runs {
        if r.emoji.is_some() {
            out.push(r);
            continue;
        }
        for piece in r.text.split_inclusive(' ') {
            let word = piece.trim_end_matches(' ');
            let spaced = word.len() != piece.len();
            if word.is_empty() {
                // Espacio suelto: se lo suma a lo anterior
                if let Some(prev) = out.last_mut() {
                    prev.space = true;
                }
                continue;
            }
            let chars: Vec<char> = word.chars().collect();
            let n = chars.chunks(MAX).count();
            for (k, chunk) in chars.chunks(MAX).enumerate() {
                out.push(Run { text: chunk.iter().collect(), space: spaced && k + 1 == n, ..r.clone() });
            }
        }
    }
    out
}

/// ¿El mensaje es solo emojis (para mostrarlos grandes)? Devuelve sus claves.
pub fn only_emojis(content: &str, custom: impl Fn(&str) -> Option<String>) -> Option<Vec<String>> {
    let t = content.trim();
    if t.is_empty() {
        return None;
    }
    let mut keys = Vec::new();
    for tok in t.split_whitespace() {
        let mut rest = tok;
        while !rest.is_empty() {
            if let Some((_, id, len)) = proto::parse_emoji_tag(rest) {
                keys.push(format!("c:{id}"));
                rest = &rest[len..];
                continue;
            }
            let inner = rest.strip_prefix(':')?;
            let end = inner.find(':')?;
            let name = &inner[..end];
            let key = if proto::emoji_index(name).is_some() { name.to_owned() } else { custom(name)? };
            keys.push(key);
            rest = &inner[end + 1..];
        }
    }
    (!keys.is_empty() && keys.len() <= 12).then_some(keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_ctx<R>(f: impl FnOnce(&Ctx) -> R) -> R {
        let names = vec!["nico".to_string(), "everyone".to_string()];
        let custom = |n: &str| (n == "pana").then(|| "c:7".to_string());
        let channels = vec![("general".to_string(), 3), ("planes".to_string(), 4)];
        f(&Ctx { mentions: &names, custom: &custom, channels: &channels })
    }

    fn texts(b: &Block) -> Vec<String> {
        b.runs.iter().map(|r| r.emoji.clone().unwrap_or_else(|| r.text.clone())).collect()
    }

    #[test]
    fn lines_quotes_code_titles() {
        with_ctx(|c| {
            let b = blocks("hola\n> cita\n# Título\n```\nfn x() {}\n```\n\nfin", c);
            let kinds: Vec<i32> = b.iter().map(|b| b.kind).collect();
            assert_eq!(kinds, vec![0, 2, 3, 1, 5, 0]);
            assert_eq!(b[3].plain, "fn x() {}");
            assert!(b[0].simple && b[1].simple);
        });
    }

    #[test]
    fn styles() {
        with_ctx(|c| {
            let b = &blocks("**ne gra** *it* __sub__ ~~ta~~ `co_de`", c)[0];
            assert!(!b.simple);
            let r = &b.runs;
            assert!(r[0].bold && r[0].text == "ne" && r[0].space && r[1].bold && r[1].text == "gra");
            assert!(r.iter().any(|x| x.italic && x.text == "it"));
            assert!(r.iter().any(|x| x.underline && x.text == "sub"));
            assert!(r.iter().any(|x| x.strike && x.text == "ta"));
            assert!(r.iter().any(|x| x.code && x.text == "co_de"));
            // Marcas sueltas y snake_case: se quedan como texto
            let b = &blocks("precio 5*3 y mi_variable_x", c)[0];
            assert!(b.simple, "{:?}", b.runs);
        });
    }

    #[test]
    fn spoilers() {
        with_ctx(|c| {
            let b = &blocks("el final: ||todos mueren|| jaja || suelto", c)[0];
            assert!(!b.simple);
            let hidden: Vec<&str> = b.runs.iter().filter(|r| r.spoiler).map(|r| r.text.as_str()).collect();
            assert_eq!(hidden, vec!["todos", "mueren"]);
            assert!(b.runs.iter().any(|r| !r.spoiler && r.text == "||"));
        });
    }

    #[test]
    fn links_mentions_emojis() {
        with_ctx(|c| {
            let b = &blocks("hola @Nico mira https://x.com/abc :fire: :pana: @nicolasito", c)[0];
            assert!(b.runs.iter().any(|r| r.mention && r.text == "@Nico"));
            assert!(b.runs.iter().any(|r| r.link == "https://x.com/abc"));
            assert_eq!(b.runs.iter().filter_map(|r| r.emoji.clone()).collect::<Vec<_>>(), vec!["fire", "c:7"]);
            assert!(!b.runs.iter().any(|r| r.mention && r.text.contains("nicolasito")));
            let long = &blocks(&format!("https://ejemplo.com/{}", "a".repeat(80)), c)[0];
            assert!(long.runs.len() > 3, "un enlace largo se corta en pedazos");
            assert!(long.runs.iter().all(|r| !r.link.is_empty()));
            let _ = texts(long);
        });
    }

    #[test]
    fn emoji_tags_from_other_servers() {
        with_ctx(|c| {
            let b = &blocks("mira <:gato:42> jaja", c)[0];
            assert_eq!(b.runs.iter().filter_map(|r| r.emoji.clone()).collect::<Vec<_>>(), vec!["c:42"]);
            assert!(!b.simple);
        });
        assert_eq!(only_emojis("<:gato:42><:gato:42> :fire:", |_| None), Some(vec!["c:42".into(), "c:42".into(), "fire".into()]));
    }

    #[test]
    fn jumbo() {
        let custom = |n: &str| (n == "pana").then(|| "c:7".to_string());
        assert_eq!(only_emojis(":fire::like: :pana:", custom).map(|v| v.len()), Some(3));
        assert!(only_emojis("hola :fire:", custom).is_none());
    }

    #[test]
    fn numbered_lists_subtext_and_named_links() {
        with_ctx(|c| {
            let b = blocks("1. primero\n2) segundo\n-# letra chica\nmira [la página](https://ejemplo.com/a) ya", c);
            assert_eq!(b[0].runs[0].text.trim(), "1.");
            assert_eq!(b[1].runs[0].text.trim(), "2.");
            assert_eq!(b[2].kind, 6);
            assert!(b[3].runs.iter().any(|r| r.link == "https://ejemplo.com/a" && r.text.starts_with("la")));
            assert!(!b[3].runs.iter().any(|r| r.text.contains("](")));
            assert!(blocks("[nada](javascript:x)", c)[0].runs.iter().all(|r| r.link.is_empty()));
        });
    }

    #[test]
    fn channel_mentions_are_links() {
        with_ctx(|c| {
            let b = &blocks("nos vemos en #planes, no en #otro", c)[0];
            assert!(b.runs.iter().any(|r| r.mention && r.link == "trokiu://canal/4" && r.text == "#planes"));
            assert!(!b.runs.iter().any(|r| r.text.contains("#otro") && r.mention));
        });
    }

    #[test]
    fn message_links_are_short_and_parse() {
        assert_eq!(parse_msg_link("trokiu://mensaje/12/345"), Some((12, 345)));
        assert_eq!(parse_msg_link("trokiu://mensaje/12"), None);
        with_ctx(|c| {
            let b = &blocks("mira trokiu://mensaje/12/345", c)[0];
            assert!(b.runs.iter().any(|r| r.link == "trokiu://mensaje/12/345" && r.text.starts_with("mensaje")));
        });
    }
}
