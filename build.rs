use std::{env, fs, path::PathBuf, process::Command};

const ICON: &str = "assets/WSR.ico";
const MANIFEST: &str = "assets/wsr.manifest";
const DELAYED: [&str; 8] = [
    "d2d1.dll",
    "dwrite.dll",
    "comctl32.dll",
    "urlmon.dll",
    "wininet.dll",
    "bcrypt.dll",
    "uiautomationcore.dll",
    "imm32.dll",
];
const LINK: [&str; 6] = [
    "/DEPENDENTLOADFLAG:0x800",
    "/NODEFAULTLIB:libucrt.lib",
    "/DEFAULTLIB:ucrt.lib",
    "/MANIFEST:EMBED",
    "/IGNORE:4199",
    "delayimp.lib",
];

fn link(argument: &str) {
    println!("cargo:rustc-link-arg-bins={argument}");
}

fn main() {
    println!("cargo:rerun-if-changed={MANIFEST}");
    println!("cargo:rerun-if-changed={ICON}");
    LINK.into_iter().for_each(link);
    for dll in DELAYED {
        link(&format!("/DELAYLOAD:{dll}"));
    }
    link(&format!("/MANIFESTINPUT:{MANIFEST}"));
    let Some(rc) = rc_exe() else {
        println!("cargo:warning=rc.exe (Windows SDK) not found: the exe will have no icon");
        return;
    };
    let [version, author, license] =
        ["VERSION", "AUTHORS", "LICENSE"].map(|name| env::var(format!("CARGO_PKG_{name}")).unwrap());
    let comma = format!("{},0", version.replace('.', ","));
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let (script, res) = (out.join("app.rc"), out.join("app.res"));
    let text = format!(
        r#"1 ICON "{ICON}"
1 VERSIONINFO FILEVERSION {comma} PRODUCTVERSION {comma}
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "{author}"
      VALUE "FileDescription", "WSR: Start menu search"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "WSR"
      VALUE "LegalCopyright", "Copyright (C) 2026 {author}. {license}"
      VALUE "OriginalFilename", "WSR.exe"
      VALUE "ProductName", "WSR"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    fs::write(&script, text).unwrap();
    assert!(
        Command::new(rc).arg("/nologo").arg("/fo").arg(&res).arg(&script).status().unwrap().success(),
        "rc.exe failed"
    );
    link(&res.display().to_string());
}

fn rc_exe() -> Option<PathBuf> {
    let kits = fs::read_dir(r"C:\Program Files (x86)\Windows Kits\10\bin").ok()?;
    kits.flatten().map(|kit| kit.path().join(r"x64\rc.exe")).filter(|rc| rc.is_file()).max()
}
