//! Vistas previas de enlaces (título, descripción e imagen), hechas por el servidor.
//!
//! Seguridad: el servidor vive junto a otras apps, así que SOLO visita IPs
//! públicas (nunca localhost, redes privadas, Tailscale ni link-local), fija la
//! IP ya comprobada (sin trucos de DNS), sigue redirecciones a mano revisando
//! cada una, y limita tiempo y tamaño.

use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use tokio::sync::Semaphore;
use trokiu_proto::{Embed, Id, ServerMsg};

use crate::{App, db, files};

/// Como mucho 4 vistas previas a la vez.
static LIMIT: Semaphore = Semaphore::const_new(4);
const HTML_LIMIT: usize = 512 * 1024;
const IMAGE_LIMIT: usize = 3 * 1024 * 1024;

pub fn spawn(app: Arc<App>, message_id: Id, author: Id, url: String, audience: Vec<Id>) {
    tokio::spawn(async move {
        let Ok(_permit) = LIMIT.acquire().await else { return };
        let Ok(Some(embed)) = tokio::time::timeout(Duration::from_secs(15), build(&app, author, &url)).await else {
            return;
        };
        if db::set_embed(&app.db, message_id, &embed).await.is_err() {
            return;
        }
        if let Ok(m) = db::load_message(&app.db, message_id).await {
            app.hub.send_to(&audience, &ServerMsg::MessageUpdated(m));
        }
    });
}

pub fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_broadcast()
                || v.is_documentation()
                || v.is_unspecified()
                || v.is_multicast()
                || o[0] == 0
                || o[0] >= 240
                || (o[0] == 100 && (o[1] & 0xc0) == 64)) // 100.64/10 (Tailscale, CGNAT)
        }
        IpAddr::V6(v) => {
            if let Some(m) = v.to_ipv4_mapped() {
                return public_ip(IpAddr::V4(m));
            }
            let s = v.segments()[0];
            !(v.is_loopback() || v.is_unspecified() || v.is_multicast() || (s & 0xfe00) == 0xfc00 || (s & 0xffc0) == 0xfe80)
        }
    }
}

/// GET seguro. Devuelve (dirección final, tipo de contenido, bytes).
async fn fetch(url: &str) -> Option<(reqwest::Url, String, Vec<u8>)> {
    let mut url = reqwest::Url::parse(url).ok()?;
    for _ in 0..4 {
        if !matches!(url.scheme(), "http" | "https") {
            return None;
        }
        let host = url.host_str()?.to_owned();
        let port = url.port_or_known_default()?;
        let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), port)).await.ok()?.collect();
        let addr = *addrs.first()?;
        if addrs.iter().any(|a| !public_ip(a.ip())) {
            return None;
        }
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(6))
            .resolve(&host, addr)
            .user_agent("Mozilla/5.0 (compatible; TrokiuBot/1.0; vista previa de enlaces)")
            .build()
            .ok()?;
        let mut resp = client.get(url.clone()).send().await.ok()?;
        if resp.status().is_redirection() {
            let loc = resp.headers().get("location")?.to_str().ok()?.to_owned();
            url = url.join(&loc).ok()?;
            continue;
        }
        if !resp.status().is_success() {
            return None;
        }
        let ct = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
        let html = ct.contains("html");
        let mut body = Vec::new();
        while let Some(chunk) = resp.chunk().await.ok()? {
            body.extend_from_slice(&chunk);
            if html && body.len() >= HTML_LIMIT {
                body.truncate(HTML_LIMIT);
                break;
            }
            if !html && body.len() > IMAGE_LIMIT {
                return None;
            }
        }
        return Some((url, ct, body));
    }
    None
}

fn clip(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n { s } else { s.chars().take(n).collect::<String>() + "…" }
}

async fn build(app: &App, author: Id, url: &str) -> Option<Embed> {
    let (final_url, ct, body) = fetch(url).await?;
    let host = final_url.host_str().unwrap_or("").trim_start_matches("www.").to_string();
    // Enlace directo a una imagen
    if ct.starts_with("image/") {
        let att = files::store_bytes(app, author, "imagen", &body).await?;
        return Some(Embed {
            url: url.into(),
            site: host,
            title: String::new(),
            description: String::new(),
            image: Some(att.id),
            image_w: att.width,
            image_h: att.height,
        });
    }
    if !ct.contains("html") {
        return None;
    }
    let html = String::from_utf8_lossy(&body);
    let meta = parse_meta(&html);
    let get = |keys: &[&str]| keys.iter().find_map(|k| meta.iter().find(|(n, v)| n == k && !v.is_empty()).map(|(_, v)| v.clone()));
    let title = get(&["og:title", "twitter:title"]).or_else(|| html_title(&html)).unwrap_or_default();
    let description = get(&["og:description", "twitter:description", "description"]).unwrap_or_default();
    if title.is_empty() && description.is_empty() {
        return None;
    }
    let mut embed = Embed {
        url: url.into(),
        site: clip(&get(&["og:site_name"]).unwrap_or(host), 60),
        title: clip(&title, 150),
        description: clip(&description, 300),
        image: None,
        image_w: 0,
        image_h: 0,
    };
    if let Some(img) = get(&["og:image:secure_url", "og:image", "og:image:url", "twitter:image", "twitter:image:src"]) {
        if let Ok(img_url) = final_url.join(&img) {
            if let Some((_, _, bytes)) = fetch(img_url.as_str()).await {
                if let Some(att) = files::store_bytes(app, author, "vista-previa", &bytes).await {
                    embed.image = Some(att.id);
                    embed.image_w = att.width;
                    embed.image_h = att.height;
                }
            }
        }
    }
    Some(embed)
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find(';').filter(|e| *e <= 10);
        let Some(end) = end else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..end];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            e if e.starts_with("#x") || e.starts_with("#X") => u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Atributos de un tag: [(nombre, valor)]
fn attrs(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let b = tag.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'>' {
            i += 1;
        }
        let name = tag[start..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            let value = if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                i += 1;
                let s = i;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                let v = &tag[s..i.min(b.len())];
                i += 1;
                v
            } else {
                let s = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                &tag[s..i]
            };
            if !name.is_empty() {
                out.push((name, decode_entities(value)));
            }
        } else if name.is_empty() {
            i += 1;
        }
    }
    out
}

/// Pares (property o name, content) de los <meta>.
pub fn parse_meta(html: &str) -> Vec<(String, String)> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(i) = lower[pos..].find("<meta") {
        let start = pos + i + 5;
        let Some(end) = lower[start..].find('>') else { break };
        let a = attrs(&html[start..start + end]);
        let key = a.iter().find(|(n, _)| n == "property" || n == "name").map(|(_, v)| v.to_ascii_lowercase());
        let content = a.iter().find(|(n, _)| n == "content").map(|(_, v)| v.trim().to_string());
        if let (Some(k), Some(c)) = (key, content) {
            out.push((k, c));
        }
        pos = start + end;
        if out.len() > 200 {
            break;
        }
    }
    out
}

fn html_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let s = lower.find("<title")?;
    let s = s + lower[s..].find('>')? + 1;
    let e = s + lower[s..].find("</title")?;
    Some(decode_entities(html[s..e].trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_ips_blocked() {
        for ip in ["127.0.0.1", "10.1.2.3", "192.168.0.10", "100.64.0.1", "169.254.1.1", "::1", "fd7a:115c::1", "0.0.0.0"] {
            assert!(!public_ip(ip.parse().unwrap()), "{ip} debería estar bloqueada");
        }
        for ip in ["93.184.216.34", "140.82.112.3", "2606:4700::1111"] {
            assert!(public_ip(ip.parse().unwrap()), "{ip} es pública");
        }
    }

    #[test]
    fn meta_parsing() {
        let html = r#"<html><head><title>Hola &amp; adiós</title>
            <meta property="og:title" content="Trokiu &#8211; chat">
            <META name='description' content="Ligero &quot;de verdad&quot;"/>
            <meta property=og:image content=https://x.com/a.png></head>"#;
        let m = parse_meta(html);
        assert!(m.contains(&("og:title".into(), "Trokiu – chat".into())));
        assert!(m.contains(&("description".into(), "Ligero \"de verdad\"".into())));
        assert!(m.contains(&("og:image".into(), "https://x.com/a.png".into())));
        assert_eq!(html_title(html).unwrap(), "Hola & adiós");
    }
}
