//! Bundles the theme gallery (themes/*.cowtheme) into the exe, so every install ships with it.
use std::fmt::Write;

fn main() {
    println!("cargo:rerun-if-changed=themes");
    let mut files: Vec<_> = std::fs::read_dir("themes")
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    files.retain(|p| p.extension().is_some_and(|x| x == "cowtheme"));
    files.sort();
    let mut out = String::from("pub const GALLERY: &[(&str, &str)] = &[\n");
    for p in files {
        println!("cargo:rerun-if-changed={}", p.display());
        let id = p.file_stem().unwrap().to_string_lossy();
        let abs = std::fs::canonicalize(&p).unwrap();
        writeln!(out, "    ({id:?}, include_str!({:?})),", abs.display().to_string()).unwrap();
    }
    out.push_str("];\n");
    let dest = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("gallery.rs");
    std::fs::write(dest, out).unwrap();
}
