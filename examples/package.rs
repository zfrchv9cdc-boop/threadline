//! Builds a complete folder and archive in `dist/`: cargo run --example package

use std::path::Path;
use std::process::Command;
use std::{env, error::Error, fs};

fn run(cmd: &mut Command) -> Result<(), Box<dyn Error>> {
    let ok = cmd.status()?.success();
    if ok {
        Ok(())
    } else {
        Err(format!("Failed: {cmd:?}").into())
    }
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        fs::create_dir_all(to)?;
        for e in fs::read_dir(from)? {
            let e = e?;
            copy(&e.path(), &to.join(e.file_name()))?;
        }
        return Ok(());
    }
    fs::copy(from, to).map(drop)
}

fn main() -> Result<(), Box<dyn Error>> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let home = env::home_dir().ok_or("no home folder")?;
    // Without this, the program would contain the name of the person who built it.
    let flags = [(here, "threadline"), (home.as_path(), "home")]
        .map(|(p, name)| format!("--remap-path-prefix={}={name}", p.display()))
        .join("\x1f");
    let cargo = |args: &[&str]| {
        let mut c = Command::new("cargo");
        c.current_dir(here)
            .args(["build", "--release", "--locked"])
            .args(args)
            .env("CARGO_ENCODED_RUSTFLAGS", &flags);
        c
    };
    // On Linux this makes one program that runs on every distribution, old or new.
    let linux = format!("{}-unknown-linux-musl", env::consts::ARCH);
    let mut program_build = vec!["--bin", "threadline"];
    if cfg!(target_os = "linux") {
        program_build.extend(["--target", &linux]);
    }
    run(&mut cargo(&program_build))?;

    let name = format!(
        "threadline-{}-{}-{}",
        env!("CARGO_PKG_VERSION"),
        env::consts::OS,
        env::consts::ARCH
    );
    let dist = here.join("dist");
    let target = env::var_os("CARGO_TARGET_DIR").map_or_else(|| here.join("target"), Into::into);
    let target: std::path::PathBuf = here.join(target);
    let out = dist.join(&name);
    if out.exists() {
        fs::remove_dir_all(&out)?;
    }
    fs::create_dir_all(out.join("bin"))?;
    let program = format!("threadline{}", env::consts::EXE_SUFFIX);
    copy(
        &target
            .join(if cfg!(target_os = "linux") {
                &linux
            } else {
                ""
            })
            .join("release")
            .join(&program),
        &out.join("bin").join(&program),
    )?;
    fs::create_dir_all(out.join("app"))?;
    for f in [
        "helper.mjs",
        "model.mjs",
        "learned.json",
        "icon.ico",
        "OFL.txt",
    ] {
        copy(&here.join("app").join(f), &out.join("app").join(f))?;
    }
    for f in [
        "docs",
        "licenses",
        "README.md",
        "LICENSE",
        "THIRD_PARTY.md",
        "PRIVACY.md",
        "SECURITY.md",
        "CHANGELOG.md",
        "CONTRIBUTING.md",
    ] {
        copy(&here.join(f), &out.join(f))?;
    }

    for secret in [
        home.to_string_lossy().into_owned(),
        home.to_string_lossy().replace('\\', "/"),
    ] {
        if fs::read(out.join("bin").join(&program))?
            .windows(secret.len())
            .any(|w| w == secret.as_bytes())
        {
            return Err("The program contains this computer's home folder name".into());
        }
    }
    // Fixed owner names, so the archive does not carry the builder's account name either.
    // Windows has its own tar, which can write zip files. Another one, such as the one from Git, cannot.
    let mut tar = Command::new(if cfg!(windows) {
        "C:\\Windows\\System32\\tar.exe"
    } else {
        "tar"
    });
    tar.current_dir(&dist);
    let archive = if cfg!(windows) {
        let zip = format!("{name}.zip");
        tar.args(["-a", "-cf", &zip, &name]);
        zip
    } else {
        let tgz = format!("{name}.tar.gz");
        tar.args(if cfg!(target_os = "macos") {
            ["--uid=0", "--gid=0", "--uname=", "--gname="].as_slice()
        } else {
            &["--owner=0", "--group=0", "--numeric-owner"]
        });
        tar.args(["-czf", &tgz, &name]);
        tgz
    };
    run(&mut tar)?;
    println!("Built dist/{archive}");
    Ok(())
}
