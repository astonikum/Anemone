fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/emoji.m");
        cc::Build::new()
            .file("src/emoji.m")
            .flag("-fobjc-arc")
            .compile("emoji");
        for framework in ["CoreText", "CoreGraphics", "Foundation", "AppKit"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
    slint_build::compile("ui/app.slint").unwrap();
}
