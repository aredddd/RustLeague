//! 给 Windows 的 exe 写入图标和版本信息。资源编译用 llvm-rc，在 Mac 上也能跑。

use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon/icon.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let var = |name: &str| env::var(name).unwrap();
    let icon = Path::new(&var("CARGO_MANIFEST_DIR")).join("assets/icon/icon.ico");
    let icon = icon.display().to_string().replace('\\', "/");
    let version = var("CARGO_PKG_VERSION");
    let numbers = ["MAJOR", "MINOR", "PATCH"].map(|n| var(&format!("CARGO_PKG_VERSION_{n}"))).join(",");
    // 图标必须是 1 号：图形库按这个号给窗口取图标
    let rc = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILEOS 0x40004
FILETYPE 1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "080404b0"
    BEGIN
      VALUE "FileDescription", "RustLeague"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "RustLeague"
      VALUE "OriginalFilename", "RustLeague.exe"
      VALUE "ProductName", "RustLeague"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x804, 1200
  END
END
"#
    );
    let file = Path::new(&var("OUT_DIR")).join("RustLeague.rc");
    fs::write(&file, rc).unwrap();
    embed_resource::compile_for(&file, ["RustLeague"], embed_resource::NONE).manifest_required().unwrap();
}
