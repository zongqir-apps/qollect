fn main() {
    println!("cargo:rerun-if-env-changed=QOLLECT_BUILD_VERSION");
    println!("cargo:rerun-if-changed=assets/icon.ico");

    let raw_ver = std::env::var("QOLLECT_BUILD_VERSION")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
    let ver = raw_ver
        .strip_prefix("gpui-v")
        .or_else(|| raw_ver.strip_prefix('v'))
        .or_else(|| raw_ver.strip_prefix('V'))
        .unwrap_or(&raw_ver)
        .trim()
        .to_string();

    println!("cargo:rustc-env=QOLLECT_APP_VERSION={ver}");

    #[cfg(target_os = "windows")]
    {
        let mut nums = [0u32; 4];
        let core = ver.split(['-', '+']).next().unwrap_or(&ver);
        for (idx, part) in core.split('.').take(4).enumerate() {
            nums[idx] = part.parse::<u32>().unwrap_or(0);
        }
        let manifest_dir = std::path::PathBuf::from(
            std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"),
        );
        let icon_path = manifest_dir
            .join("assets")
            .join("icon.ico")
            .to_string_lossy()
            .replace('\\', "\\\\");
        let file_ver_comma = format!("{},{},{},{}", nums[0], nums[1], nums[2], nums[3]);
        let file_ver_dot = format!("{}.{}.{}.{}", nums[0], nums[1], nums[2], nums[3]);
        let rc_content = format!(
            "1 ICON \"{icon_path}\"\n\
             \n\
             1 VERSIONINFO\n\
             FILEVERSION {file_ver_comma}\n\
             PRODUCTVERSION {file_ver_comma}\n\
             FILEOS 0x40004\n\
             FILETYPE 0x1\n\
             BEGIN\n\
               BLOCK \"StringFileInfo\"\n\
               BEGIN\n\
                 BLOCK \"040904B0\"\n\
                 BEGIN\n\
                   VALUE \"CompanyName\", \"Qollect Team\"\n\
                   VALUE \"FileDescription\", \"Qollect Native Clipboard Manager\"\n\
                   VALUE \"FileVersion\", \"{file_ver_dot}\"\n\
                   VALUE \"InternalName\", \"qollect-gpui\"\n\
                   VALUE \"OriginalFilename\", \"qollect-gpui.exe\"\n\
                   VALUE \"ProductName\", \"Qollect\"\n\
                   VALUE \"ProductVersion\", \"{ver}\"\n\
                 END\n\
               END\n\
               BLOCK \"VarFileInfo\"\n\
               BEGIN\n\
                 VALUE \"Translation\", 0x0409, 1200\n\
               END\n\
             END\n"
        );
        let out_dir = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
        let rc_path = out_dir.join("qollect-gpui-version.rc");
        std::fs::write(&rc_path, rc_content).expect("write generated .rc");
        embed_resource::compile(&rc_path, embed_resource::NONE)
            .manifest_required()
            .unwrap_or_else(|err| {
                panic!("failed to compile Windows resource {}: {err}", rc_path.display())
            });
    }
}
