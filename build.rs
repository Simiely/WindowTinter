use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");

    // 版本号唯一来源：Cargo.toml（CARGO_PKG_VERSION），PE 资源版本信息自动同步生成
    let ver_str = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let nums: Vec<u32> = ver_str
        .split('.')
        .map(|p| p.split('-').next().unwrap_or("0").parse().unwrap_or(0))
        .collect();
    let (a, b, c) = (nums.first().copied().unwrap_or(0), nums.get(1).copied().unwrap_or(0), nums.get(2).copied().unwrap_or(0));
    let d = nums.get(3).copied().unwrap_or(0);
    let comma_ver = format!("{a},{b},{c},{d}");
    let four_str = format!("{a}.{b}.{c}.{d}");

    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let base_rc = std::fs::read_to_string("app.rc").unwrap_or_else(|_| "1 ICON \"assets/app.ico\"\n1 24 \"assets/app.manifest\"\n".into());
    let versioned_rc_content = format!(
        "{base_rc}\n1 VERSIONINFO\nFILEVERSION {comma_ver}\nPRODUCTVERSION {comma_ver}\nFILEFLAGSMASK 0x3fL\nFILEFLAGS 0x0L\nFILEOS 0x40004L\nFILETYPE 0x1L\nFILESUBTYPE 0x0L\nBEGIN\n    BLOCK \"StringFileInfo\"\n    BEGIN\n        BLOCK \"040904b0\"\n        BEGIN\n            VALUE \"CompanyName\", \"Simiely\"\n            VALUE \"FileDescription\", \"WindowTinter (Rust Native)\"\n            VALUE \"FileVersion\", \"{four_str}\"\n            VALUE \"InternalName\", \"WindowTinter\"\n            VALUE \"OriginalFilename\", \"WindowTinter.exe\"\n            VALUE \"ProductName\", \"WindowTinter\"\n            VALUE \"ProductVersion\", \"{four_str}\"\n        END\n    END\n    BLOCK \"VarFileInfo\"\n    BEGIN\n        VALUE \"Translation\", 0x0409, 1200\n    END\nEND\n"
    );

    let out_dir = std::env::var("OUT_DIR").unwrap();
    let rc_path = PathBuf::from(&out_dir).join("windowtinter_versioned.rc");
    std::fs::write(&rc_path, versioned_rc_content).unwrap();
    let obj = format!("{}/windowtinter_res.o", out_dir);

    let status = Command::new("windres")
        .arg("--input-format=rc")
        .arg("--output-format=coff")
        .arg("-I")
        .arg(&manifest_dir)
        .arg(&rc_path)
        .arg(&obj)
        .status();
    match status {
        Ok(s) if s.success() => {
            println!("cargo:rustc-link-arg-bin=WindowTinter={}", obj);
        }
        other => {
            println!("cargo:warning=windres failed ({:?}); building without embedded icon", other);
        }
    }
}
