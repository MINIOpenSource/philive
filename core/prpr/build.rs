fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let has_server = std::env::var("CARGO_FEATURE_SERVER").is_ok();
    if target_os == "macos" && has_server {
        let syphon_dir = std::path::PathBuf::from("../../vendor/syphon");
        println!("cargo:rerun-if-changed={}", syphon_dir.display());
        let mut build = cc::Build::new();
        build
            .include(&syphon_dir)
            .include(syphon_dir.join("include"))
            .flag("-fobjc-arc")
            .flag("-include")
            .flag(syphon_dir.join("Syphon_Prefix.pch").to_string_lossy().as_ref())
            .define("SYPHON_CORE_SHARE", "1")
            .define("GL_SILENCE_DEPRECATION", "1")
            .warnings(false);

        for src in [
            "SyphonDispatch.c",
            "SyphonCGL.c",
            "SyphonOpenGLFunctions.c",
            "SyphonPrivate.m",
            "SyphonMessaging.m",
            "SyphonMessageQueue.m",
            "SyphonMessageSender.m",
            "SyphonMessageReceiver.m",
            "SyphonCFMessageSender.m",
            "SyphonCFMessageReceiver.m",
            "SyphonImageBase.m",
            "SyphonOpenGLImage.m",
            "SyphonImage.m",
            "SyphonIOSurfaceImageCore.m",
            "SyphonIOSurfaceImageLegacy.m",
            "SyphonGLShader.m",
            "SyphonGLVertices.m",
            "SyphonServerGLShader.m",
            "SyphonServerGLVertices.m",
            "SyphonServerRendererGL.m",
            "SyphonServerRendererCoreGL.m",
            "SyphonServerRendererLegacyGL.m",
            "SyphonServerConnectionManager.m",
            "SyphonServerBase.m",
            "SyphonServer.m",
            "SyphonOpenGLServer.m",
            "philive_syphon_bridge.m",
        ] {
            build.file(syphon_dir.join(src));
        }
        build.compile("philive_syphon");

        println!("cargo:rustc-link-lib=framework=Cocoa");
        println!("cargo:rustc-link-lib=framework=OpenGL");
        println!("cargo:rustc-link-lib=framework=IOSurface");
        println!("cargo:rustc-link-lib=framework=CoreVideo");
        println!("cargo:rustc-link-lib=framework=QuartzCore");
        println!("cargo:rustc-link-lib=framework=CoreFoundation");
    }
}
