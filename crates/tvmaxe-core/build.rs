//! Compiles the translations into the binary: every `po/<language>.po` becomes
//! an entry of `CATALOGS`, so adding a language means adding a file.

use std::path::Path;

fn main() {
    let po = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../po");
    println!("cargo::rerun-if-changed={}", po.display());

    let mut files: Vec<_> = std::fs::read_dir(&po)
        .unwrap_or_else(|e| panic!("{}: {e}", po.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "po"))
        .collect();
    files.sort();

    let mut code = String::from("pub(super) const CATALOGS: &[(&str, &str)] = &[\n");
    for path in files {
        let path = path.canonicalize().unwrap();
        let language = path.file_stem().unwrap().to_str().unwrap();
        code += &format!("    ({language:?}, include_str!({path:?})),\n");
    }
    code += "];\n";
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("catalogs.rs");
    std::fs::write(out, code).unwrap();
}
