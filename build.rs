//! Puts app/icon.ico into the Windows program (Explorer, taskbar), using the Windows resource compiler.
//! No crates needed. If rc.exe cannot be found the build still succeeds, just without the icon.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=app/icon.ico");
    let is = |name: &str, value: &str| env::var(name).as_deref() == Ok(value);
    if !is("CARGO_CFG_TARGET_OS", "windows") || !is("CARGO_CFG_TARGET_ENV", "msvc") {
        return;
    }
    let (Some(here), Some(out)) = (
        env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from),
        env::var_os("OUT_DIR").map(PathBuf::from),
    ) else {
        return;
    };
    let script = out.join("threadline.rc");
    let res = out.join("threadline.res");
    let icon = here
        .join("app/icon.ico")
        .display()
        .to_string()
        .replace('\\', "/");
    let made = fs::write(&script, format!("1 ICON \"{icon}\"\n")).is_ok()
        && Command::new(find_rc().unwrap_or_else(|| "rc.exe".into()))
            .arg("/nologo")
            .arg(format!("/fo{}", res.display()))
            .arg(&script)
            .status()
            .is_ok_and(|s| s.success());
    if made {
        println!("cargo:rustc-link-arg-bins={}", res.display());
    } else {
        println!("cargo:warning=the program icon was left out, because rc.exe did not run");
    }
}

/// The newest Windows SDK resource compiler in its usual place.
fn find_rc() -> Option<PathBuf> {
    let base = Path::new(&env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
    let arch = if env::consts::ARCH == "aarch64" {
        "arm64"
    } else {
        "x64"
    };
    let mut versions: Vec<PathBuf> = fs::read_dir(base)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .collect();
    versions.sort();
    versions
        .into_iter()
        .rev()
        .map(|v| v.join(arch).join("rc.exe"))
        .find(|p| p.is_file())
}
