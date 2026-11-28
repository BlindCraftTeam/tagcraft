//! Builds the OCR engine into TagCraft: Leptonica 1.87.0 and Tesseract 5.5.4 from the sources
//! kept in third_party/ (see third_party/README.md), as static libraries without image-file,
//! network, archive, OpenMP or training support, so the program needs nothing installed for
//! OCR. The first build takes a few minutes; later builds reuse the result in target/.

use std::path::{Path, PathBuf};

fn static_lib(dir: &Path, prefix: &str) -> String {
    let rd = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if n.starts_with(prefix) && n.ends_with(".a") {
            return n.trim_start_matches("lib").trim_end_matches(".a").to_string();
        }
    }
    panic!("no lib{prefix}*.a in {}", dir.display());
}

fn main() {
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let lept_src = here.join("third_party/leptonica-1.87.0");
    let tess_src = here.join("third_party/tesseract-5.5.4");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=third_party/leptonica-1.87.0/CMakeLists.txt");
    println!("cargo:rerun-if-changed=third_party/tesseract-5.5.4/CMakeLists.txt");

    let common = |c: &mut cmake::Config| {
        c.profile("Release")
            // CMake 4 refuses old minimum-version lines; both projects build fine with 3.5 policies
            .define("CMAKE_POLICY_VERSION_MINIMUM", "3.5")
            .define("BUILD_SHARED_LIBS", "OFF")
            // Rust programs are position independent, so the static libraries must be too
            .define("CMAKE_POSITION_INDEPENDENT_CODE", "ON")
            .define("CMAKE_INSTALL_LIBDIR", "lib")
            .define("SW_BUILD", "OFF");
    };

    let mut lept = cmake::Config::new(&lept_src);
    common(&mut lept);
    lept.define("BUILD_PROG", "OFF")
        .define("ENABLE_ZLIB", "OFF")
        .define("ENABLE_PNG", "OFF")
        .define("ENABLE_GIF", "OFF")
        .define("ENABLE_JPEG", "OFF")
        .define("ENABLE_TIFF", "OFF")
        .define("ENABLE_WEBP", "OFF")
        .define("ENABLE_OPENJPEG", "OFF")
        .define("CMAKE_DISABLE_FIND_PACKAGE_ZLIB", "ON")
        .define("CMAKE_DISABLE_FIND_PACKAGE_PNG", "ON")
        .define("CMAKE_DISABLE_FIND_PACKAGE_GIF", "ON")
        .define("CMAKE_DISABLE_FIND_PACKAGE_JPEG", "ON")
        .define("CMAKE_DISABLE_FIND_PACKAGE_TIFF", "ON")
        .define("CMAKE_DISABLE_FIND_PACKAGE_WebP", "ON")
        .define("CMAKE_DISABLE_FIND_PACKAGE_OpenJPEG", "ON")
        .define("CMAKE_DISABLE_FIND_PACKAGE_PkgConfig", "ON");
    let lept_out = lept.build();

    let mut tess = cmake::Config::new(&tess_src);
    common(&mut tess);
    tess.define("Leptonica_DIR", lept_out.join("lib/cmake/leptonica"))
        .define("CMAKE_PREFIX_PATH", &lept_out)
        .define("BUILD_TRAINING_TOOLS", "OFF")
        .define("BUILD_TESTS", "OFF")
        .define("OPENMP_BUILD", "OFF")
        .define("GRAPHICS_DISABLED", "ON")
        .define("DISABLE_ARCHIVE", "ON")
        .define("DISABLE_CURL", "ON")
        .define("DISABLE_TIFF", "ON")
        .define("ENABLE_LTO", "OFF")
        .define("ENABLE_NATIVE", "OFF")
        .define("ENABLE_CCACHE", "OFF")
        .define("INSTALL_CONFIGS", "OFF")
        .define("CMAKE_DISABLE_FIND_PACKAGE_PkgConfig", "ON")
        .define("CMAKE_DISABLE_FIND_PACKAGE_OpenMP", "ON");
    let tess_out = tess.build();

    let (tl, ll) = (tess_out.join("lib"), lept_out.join("lib"));
    println!("cargo:rustc-link-search=native={}", tl.display());
    println!("cargo:rustc-link-search=native={}", ll.display());
    println!("cargo:rustc-link-lib=static={}", static_lib(&tl, "libtesseract"));
    println!("cargo:rustc-link-lib=static={}", static_lib(&ll, "libleptonica"));
    println!("cargo:rustc-link-lib=dylib=stdc++");
    println!("cargo:rustc-link-lib=dylib=m");
}
