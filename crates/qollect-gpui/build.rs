fn main() {
    println!("cargo:rerun-if-changed=assets/qollect-gpui.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(target_os = "windows")]
    {
        let _ = embed_resource::compile("assets/qollect-gpui.rc", embed_resource::NONE);
    }
}
