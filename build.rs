use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let assets = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("assets");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    list_icons(&assets.join("icons"), &out.join("icons.rs"));
    compile_page(&assets.join("web"), &out.join("web"));
}

fn list_icons(from: &Path, list: &Path) {
    println!("cargo::rerun-if-changed={}", from.display());
    let files = std::fs::read_dir(from).unwrap().map(|entry| entry.unwrap().path());
    let mut icons: Vec<PathBuf> = files.filter(|path| path.extension().is_some_and(|e| e == "png")).collect();
    // Without the extension: "rocket-fuel.png" goes before "rocket.png", and the icons are searched by name.
    icons.sort_by_key(|path| path.file_stem().unwrap().to_owned());
    let row = |path: &PathBuf| format!("({:?}, include_bytes!({path:?})),\n", path.file_stem().unwrap());
    std::fs::write(list, format!("&[\n{}]", icons.iter().map(row).collect::<String>())).unwrap();
}

fn compile_page(web: &Path, out: &Path) {
    for source in ["src", "tsconfig.json", "package-lock.json"] {
        println!("cargo::rerun-if-changed={}", web.join(source).display());
    }
    let compiler = web.join("node_modules/typescript/bin/tsc");
    println!("cargo::rerun-if-changed={}", compiler.display());
    if !compiler.is_file() {
        println!("cargo::error=TypeScript is not installed. Run: npm ci --prefix assets/web");
        return;
    }
    match Command::new("node").arg(compiler).arg("--project").arg(web).arg("--outDir").arg(out).output() {
        Ok(result) if result.status.success() => {}
        Ok(result) => {
            for line in String::from_utf8_lossy(&result.stdout).lines() {
                println!("cargo::error={line}");
            }
        }
        Err(e) => println!("cargo::error=cannot run node: {e}"),
    }
}
