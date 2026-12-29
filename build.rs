// Intègre l’icône dans les exécutables Windows.
use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=icon.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR fourni par Cargo"));
    let msvc = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let (tool, resource) = if msvc {
        ("rc.exe", out.join("app.res"))
    } else if cfg!(windows) {
        ("windres", out.join("app-resource.o"))
    } else {
        ("x86_64-w64-mingw32-windres", out.join("app-resource.o"))
    };
    let mut command = Command::new(tool);
    if msvc {
        command
            .args(["/nologo", "/fo"])
            .arg(&resource)
            .arg("app.rc");
    } else {
        command.args(["app.rc", "-O", "coff", "-o"]).arg(&resource);
    }
    match command.status() {
        Ok(status) if status.success() => println!("cargo:rustc-link-arg={}", resource.display()),
        Ok(status) => {
            println!("cargo:warning=Échec de {tool} ({status}) lors de la compilation de app.rc.")
        }
        Err(error) => {
            println!("cargo:warning=Impossible de lancer {tool} pour compiler app.rc : {error}")
        }
    }
}
