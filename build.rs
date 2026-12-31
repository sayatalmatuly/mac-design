use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=shaders/glass.hlsl");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let kits =
        PathBuf::from(env::var_os("ProgramFiles(x86)").unwrap()).join(r"Windows Kits\10\bin");
    let fxc = fs::read_dir(kits)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path().join(r"x64\fxc.exe"))
        .filter(|path| path.is_file())
        .max()
        .unwrap_or_else(|| "fxc.exe".into());
    for (entry, profile) in [
        ("vs", "vs_5_0"),
        ("ps", "ps_5_0"),
        ("dock", "ps_5_0"),
        ("controls", "ps_5_0"),
        ("search", "ps_5_0"),
    ] {
        let status = Command::new(&fxc)
            .args(["/nologo", "/WX", "/O3", "/T", profile, "/E", entry, "/Fo"])
            .arg(out.join(entry))
            .arg("shaders/glass.hlsl")
            .status()
            .expect("Install Windows SDK with fxc.exe");
        assert!(status.success(), "Failed to compile {entry}");
    }
}
