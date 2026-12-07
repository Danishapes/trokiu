use std::{env, path::PathBuf, process::Command};

fn main() {
    // Las imágenes se pre-procesan al compilar: la app no necesita decodificar PNG al arrancar.
    let config = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedForSoftwareRenderer);
    slint_build::compile_with_config("ui/app.slint", config).expect("error en la interfaz Slint");

    // Emojis incluidos (Twemoji, bajados por assets.sh): tabla código → PNG dentro del .exe
    println!("cargo:rerun-if-changed=ui/emoji/tw");
    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("ui/emoji/tw");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "png")).collect())
        .unwrap_or_default();
    files.sort();
    let mut code = String::from("pub static EMOJI_PNG: &[(&str, &[u8])] = &[\n");
    for p in &files {
        let stem = p.file_stem().unwrap().to_string_lossy();
        code.push_str(&format!("    ({stem:?}, include_bytes!({:?})),\n", p.display().to_string()));
    }
    code.push_str("];\n");
    std::fs::write(PathBuf::from(env::var("OUT_DIR").unwrap()).join("emoji_png.rs"), code).unwrap();

    // Icono y datos del .exe en Windows (compilando desde Linux con mingw).
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/trokiu.rc");
        println!("cargo:rerun-if-changed=assets/trokiu.ico");
        let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("trokiu-res.o");
        let windres = if cfg!(windows) { "windres" } else { "x86_64-w64-mingw32-windres" };
        let ok = Command::new(windres)
            .args(["--input-format=rc", "--output-format=coff", "-I", "assets", "-i", "assets/trokiu.rc", "-o"])
            .arg(&out)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(ok, "windres falló: ¿está instalado mingw-w64?");
        println!("cargo:rustc-link-arg-bins={}", out.display());
    }
}
