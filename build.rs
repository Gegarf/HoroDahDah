// Script de compilation facultatif pour intégrer la ressource Windows app.rc.
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=icon.ico");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();

    // N'exécuter windres QUE si on compile explicitement pour Windows ET qu'on est sur Windows
    // (ou qu'on a le toolchain cross-compilateur adéquat)
    if target_os == "windows" {
        let out_dir = std::env::var("OUT_DIR").unwrap();
        let res_path = format!("{}/app.res", out_dir);

        // Utiliser llvm-windres ou windres selon ce qui est disponible,
        // ou désactiver si on est sur Linux sans cross-compilateur Windows configuré
        let windres_cmd = if cfg!(target_os = "windows") {
            "windres"
        } else {
            "x86_64-w64-mingw32-windres"
        };

        if let Ok(status) = Command::new(windres_cmd)
            .args(&["app.rc", "-O", "coff", "-o", &res_path])
            .status()
        {
            if status.success() {
                println!("cargo:rustc-link-arg={}", res_path);
            }
        }
    }
}
