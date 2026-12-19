fn main() {
    #[cfg(target_os = "macos")]
    compile_macos_native_helpers();
}

#[cfg(target_os = "macos")]
fn compile_macos_native_helpers() {
    use std::path::PathBuf;
    use std::process::Command;

    println!("cargo:rerun-if-changed=native/macos_vision_ocr.m");
    println!("cargo:rerun-if-changed=native/macos_bg_launch.m");

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR not set"));
    let ocr_obj = out_dir.join("macos_vision_ocr.o");
    let bg_obj = out_dir.join("macos_bg_launch.o");
    let lib_path = out_dir.join("libskyglide_vision_ocr.a");

    for (src, obj) in [
        ("native/macos_vision_ocr.m", &ocr_obj),
        ("native/macos_bg_launch.m", &bg_obj),
    ] {
        let status = Command::new("/usr/bin/clang")
            .args([
                "-c",
                "-fobjc-arc",
                "-O2",
                "-Wall",
                "-Wextra",
                "-Werror",
                src,
                "-o",
            ])
            .arg(obj)
            .status()
            .unwrap_or_else(|e| panic!("failed to invoke /usr/bin/clang for {src}: {e}"));
        assert!(status.success(), "clang failed compiling {src} ({status})");
    }

    let ar_status = Command::new("/usr/bin/ar")
        .args(["rcs"])
        .arg(&lib_path)
        .arg(&ocr_obj)
        .arg(&bg_obj)
        .status()
        .expect("failed to invoke /usr/bin/ar for libskyglide_vision_ocr.a");
    assert!(
        ar_status.success(),
        "ar failed archiving libskyglide_vision_ocr.a ({ar_status})"
    );

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=skyglide_vision_ocr");
    println!("cargo:rustc-link-lib=framework=Vision");
    println!("cargo:rustc-link-lib=framework=Foundation");
    println!("cargo:rustc-link-lib=framework=AppKit");
    println!("cargo:rustc-link-lib=framework=CoreGraphics");
    println!("cargo:rustc-link-lib=framework=ImageIO");
}
