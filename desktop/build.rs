fn main() {
    let ffmpeg = "../ffmpeg/out";
    println!("cargo::rerun-if-changed=csrc/decode.c");
    println!("cargo::rerun-if-changed={ffmpeg}");
    assert!(
        std::path::Path::new(ffmpeg).join("avcodec.lib").exists(),
        "run ffmpeg/build.sh first (Linux or WSL)"
    );
    cc::Build::new()
        .file("csrc/decode.c")
        .include(format!("{ffmpeg}/include"))
        .compile("phonecam_decode");
    let here = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo::rustc-link-search={here}/{ffmpeg}");
    println!("cargo::rustc-link-lib=dylib=avcodec");
    println!("cargo::rustc-link-lib=dylib=avutil");
    // Windows looks for DLLs next to the program: target/<profile>, and deps for tests.
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    // Cargo versions nest OUT_DIR differently, but always inside <profile>/build.
    let build = out.ancestors().find(|d| d.ends_with("build")).unwrap();
    let profile = build.parent().unwrap();
    for dll in ["avcodec-62.dll", "avutil-60.dll"] {
        for dir in [profile.to_path_buf(), profile.join("deps")] {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::copy(format!("{ffmpeg}/{dll}"), dir.join(dll)).unwrap();
        }
    }
}
