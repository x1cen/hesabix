//! Embeds the multi-resolution Windows application icon (resource ID 1) when
//! compiling the GPUI desktop binary on Windows hosts.

fn main() {
    println!("cargo:rerun-if-changed=resources/hesabix.rc");
    println!("cargo:rerun-if-changed=../../packaging/windows/hesabix.ico");

    #[cfg(windows)]
    {
        let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
        let desktop_ui = std::env::var_os("CARGO_FEATURE_DESKTOP_UI").is_some();
        if target_os == "windows" && desktop_ui {
            if let embed_resource::CompilationResult::Failed(err) =
                embed_resource::compile("resources/hesabix.rc", embed_resource::NONE)
            {
                eprintln!("Failed to compile Windows icon resource: {err}");
                std::process::exit(1);
            }
        }
    }
}
