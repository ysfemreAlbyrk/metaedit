use std::env;
use std::path::PathBuf;
use std::process::Command;

/// Embeds assets/icon.ico into the Windows exe (Explorer file icon).
/// Uses `windres` → COFF .res → passed to link.exe. Cosmetic only: if no
/// resource compiler is available the build still succeeds.
fn main() {
    if env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() != "windows" {
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico = manifest.join("../../assets/icon.ico").canonicalize().unwrap();
    let rc = out.join("metaedit.rc");
    let res = out.join("metaedit.res");

    let mut script = format!("1 ICON \"{}\"\n", ico.display().to_string().replace('\\', "\\\\"));
    // version info shown in exe Properties → Details
    script.push_str(
        "1 VERSIONINFO\nFILEVERSION 0,1,0,0\nPRODUCTVERSION 0,1,0,0\n\
         BEGIN\nBLOCK \"StringFileInfo\"\nBEGIN\nBLOCK \"040904b0\"\nBEGIN\n\
         VALUE \"FileDescription\", \"metaedit GUI\"\n\
         VALUE \"ProductName\", \"metaedit\"\n\
         VALUE \"LegalCopyright\", \"MIT License\"\n\
         END\nEND\nBLOCK \"VarFileInfo\"\nBEGIN\nVALUE \"Translation\", 0x409, 1200\nEND\nEND\n",
    );
    std::fs::write(&rc, &script).unwrap();

    let compiled = Command::new("windres")
        .arg(&rc)
        .args(["-O", "coff", "-o"])
        .arg(&res)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if compiled {
        println!("cargo:rustc-link-arg={}", res.display());
    } else {
        println!("cargo:warning=no windres — exe keeps the default file icon");
    }
}
