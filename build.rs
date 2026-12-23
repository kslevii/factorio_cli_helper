use std::path::PathBuf;
use std::process::Command;

fn main() {
    let web = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("assets/web");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("web");
    for source in ["src", "tsconfig.json", "package-lock.json"] {
        println!("cargo::rerun-if-changed={}", web.join(source).display());
    }
    let compiler = web.join("node_modules/typescript/bin/tsc");
    println!("cargo::rerun-if-changed={}", compiler.display());
    if !compiler.is_file() {
        println!("cargo::error=TypeScript is not installed. Run: npm ci --prefix assets/web");
        return;
    }
    match Command::new("node").arg(compiler).arg("--project").arg(&web).arg("--outDir").arg(out).output() {
        Ok(result) if result.status.success() => {}
        Ok(result) => {
            for line in String::from_utf8_lossy(&result.stdout).lines() {
                println!("cargo::error={line}");
            }
        }
        Err(e) => println!("cargo::error=cannot run node: {e}"),
    }
}
