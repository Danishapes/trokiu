//! Emojis incluidos (Twemoji): las imágenes vienen dentro del .exe y se
//! decodifican una sola vez, cuando se usan por primera vez.

use std::{cell::RefCell, collections::HashMap};

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use trokiu_proto as proto;

include!(concat!(env!("OUT_DIR"), "/emoji_png.rs"));

thread_local! {
    static CACHE: RefCell<HashMap<&'static str, Image>> = RefCell::new(HashMap::new());
}

/// Imagen de un emoji incluido por su nombre (`fire`, `like`…).
pub fn image(name: &str) -> Option<Image> {
    let (key, code) = proto::EMOJIS.iter().find(|e| e.0 == name).copied()?;
    if let Some(img) = CACHE.with_borrow(|c| c.get(key).cloned()) {
        return Some(img);
    }
    let bytes = EMOJI_PNG.iter().find(|(c, _)| *c == code)?.1;
    let rgba = image::load_from_memory(bytes).ok()?.to_rgba8();
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(rgba.width(), rgba.height());
    buf.make_mut_bytes().copy_from_slice(rgba.as_raw());
    let img = Image::from_rgba8(buf);
    CACHE.with_borrow_mut(|c| c.insert(key, img.clone()));
    Some(img)
}

/// Nombres de los emojis incluidos que contienen `q`.
pub fn search(q: &str) -> Vec<&'static str> {
    let q = q.trim().trim_matches(':').to_lowercase();
    proto::EMOJIS.iter().map(|e| e.0).filter(|n| q.is_empty() || n.contains(&q)).collect()
}
