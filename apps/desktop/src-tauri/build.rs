fn main() {
    #[cfg(target_os = "macos")]
    {
        println!("cargo:rerun-if-changed=src/print_macos.m");
        cc::Build::new()
            .file("src/print_macos.m")
            .flag("-fobjc-arc")
            .compile("ofd_print_macos");
        println!("cargo:rustc-link-lib=framework=AppKit");
        println!("cargo:rustc-link-lib=framework=PDFKit");
    }
    tauri_build::build()
}
