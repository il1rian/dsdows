use std::{env, io, path::PathBuf, process::Command};

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=window.rc");
    println!("cargo:rerun-if-changed=dsdows.ico");
    println!("cargo:rerun-if-changed=app.manifest");
    let out =
        PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("missing OUT_DIR"))?);
    let msvc = env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|s| s == "msvc");
    let file = out.join(if msvc { "window.res" } else { "window.o" });
    let result = if msvc {
        Command::new("rc.exe")
            .arg("/fo")
            .arg(&file)
            .arg("window.rc")
            .status()?
    } else {
        Command::new("x86_64-w64-mingw32-windres")
            .args(["-i", "window.rc", "-O", "coff", "-o"])
            .arg(&file)
            .status()?
    };
    if !result.success() {
        return Err(io::Error::other("Windows resource compiler failed"));
    }
    println!("cargo:rustc-link-arg-bin=dsdows={}", file.display());
    Ok(())
}
