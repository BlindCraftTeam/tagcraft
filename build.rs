//! Builds the OCR engine into TagCraft: Leptonica 1.87.0 and Tesseract 5.5.4 from the sources
//! kept in third_party/ (see third_party/README.md), as static libraries without image-file,
//! network, archive, OpenMP or training support, so the program needs nothing installed for
//! OCR. The first build takes a few minutes; later builds reuse the result in target/.

use std::path::{Path, PathBuf};

/// The link name of the static library `name` in `dir`: libtesseract.a / libleptonica.a with
/// GCC, tesseract55.lib / leptonica-1.87.0.lib with MSVC (clang-cl).
fn static_lib(dir: &Path, name: &str) -> String {
    let rd = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if let Some(stem) = n.strip_suffix(".a").map(|s| s.trim_start_matches("lib")).or_else(|| n.strip_suffix(".lib")) {
            if stem.starts_with(name) {
                return stem.to_string();
            }
        }
    }
    panic!("no static {name} library in {}", dir.display());
}

fn main() {
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let lept_src = here.join("third_party/leptonica-1.87.0");
    let tess_src = here.join("third_party/tesseract-5.5.4");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=third_party/leptonica-1.87.0/CMakeLists.txt");
    println!("cargo:rerun-if-changed=third_party/tesseract-5.5.4/CMakeLists.txt");
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");

    let common = |c: &mut cmake::Config| {
        if msvc {
            // The Windows build links the C runtime statically (+crt-static in .cargo/config.toml),
            // so TagCraft.exe needs no Visual C++ runtime installed; both libraries must match.
            c.define("CMAKE_POLICY_DEFAULT_CMP0091", "NEW").define("CMAKE_MSVC_RUNTIME_LIBRARY", "MultiThreaded").static_crt(true);
        }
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
    // Tesseract runs a test program to ask whether Leptonica reads TIFF; a cross-build (Windows
    // from Linux, Intel macOS on Apple silicon) can't run it. Leptonica is built without TIFF
    // above, so the answer is "no" (non-zero).
    tess.define("LEPT_TIFF_RESULT", "1");
    if msvc {
        // Build only the library TagCraft links. Tesseract's own tesseract.exe asks for
        // "Ws2_32.lib", which the case-sensitive Linux copy of the Windows SDK names ws2_32.lib.
        tess.build_target("libtesseract");
    }
    let tess_out = tess.build();

    // the library is installed to lib/, or left in the build folder when only it was built
    // (build/Release/ with a Visual Studio generator, as on Windows itself; build/ with Ninja,
    // as in the cross-build from Linux)
    let tl = if msvc {
        let b = tess_out.join("build");
        let vs = b.join("Release");
        let has_lib = |d: &Path| std::fs::read_dir(d).map(|rd| rd.flatten().any(|e| e.file_name().to_string_lossy().ends_with(".lib"))).unwrap_or(false);
        if has_lib(&vs) { vs } else { b }
    } else {
        tess_out.join("lib")
    };
    let ll = lept_out.join("lib");
    println!("cargo:rustc-link-search=native={}", tl.display());
    println!("cargo:rustc-link-search=native={}", ll.display());
    println!("cargo:rustc-link-lib=static={}", static_lib(&tl, "tesseract"));
    println!("cargo:rustc-link-lib=static={}", static_lib(&ll, "leptonica"));
    if msvc {
        // the C++ runtime comes with the static C runtime; Tesseract uses Windows sockets/OLE bits
        println!("cargo:rustc-link-lib=dylib=ws2_32");
        windows_resources(&here);
    } else if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // Apple's compilers use LLVM's C++ library
        println!("cargo:rustc-link-lib=dylib=c++");
    } else {
        println!("cargo:rustc-link-lib=dylib=stdc++");
        println!("cargo:rustc-link-lib=dylib=m");
    }
}

/// Windows: puts the program icon and version details into TagCraft.exe, so Explorer, the
/// Start menu and the installer show them. Needs llvm-rc (or rc.exe) on the build machine.
fn windows_resources(here: &Path) {
    let ico = here.join("packaging/windows/tagcraft.ico");
    println!("cargo:rerun-if-changed={}", ico.display());
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ver = std::env::var("CARGO_PKG_VERSION").unwrap();
    let mut nums: Vec<String> = ver.split(['.', '-']).take(3).map(String::from).collect();
    nums.resize(3, "0".into());
    let commas = format!("{},0", nums.join(","));
    let rc = format!(
        "1 ICON \"{}\"\n1 VERSIONINFO\nFILEVERSION {commas}\nPRODUCTVERSION {commas}\nBEGIN\n BLOCK \"StringFileInfo\"\n BEGIN\n  BLOCK \"040904B0\"\n  BEGIN\n   VALUE \"CompanyName\", \"BlindCraftTeam\"\n   VALUE \"FileDescription\", \"TagCraft PDF accessibility editor\"\n   VALUE \"FileVersion\", \"{ver}\"\n   VALUE \"ProductName\", \"TagCraft\"\n   VALUE \"ProductVersion\", \"{ver}\"\n   VALUE \"LegalCopyright\", \"Apache License 2.0\"\n   VALUE \"OriginalFilename\", \"TagCraft.exe\"\n  END\n END\n BLOCK \"VarFileInfo\"\n BEGIN\n  VALUE \"Translation\", 0x409, 1200\n END\nEND\n",
        ico.display().to_string().replace('\\', "/")
    );
    let rc_path = out.join("tagcraft.rc");
    let res_path = out.join("tagcraft.res");
    std::fs::write(&rc_path, rc).unwrap();
    let ok = ["llvm-rc", "rc"].iter().any(|tool| {
        std::process::Command::new(tool)
            .args(["/nologo", "/fo"])
            .arg(&res_path)
            .arg(&rc_path)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    });
    if !ok {
        panic!("couldn't compile the Windows resources: install llvm-rc (Arch: llvm) or use rc.exe");
    }
    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}
