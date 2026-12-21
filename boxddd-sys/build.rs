use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[path = "build/overlay.rs"]
mod overlay;

#[derive(Debug)]
struct NativeConfig {
    manifest_dir: PathBuf,
    out_dir: PathBuf,
    target_arch: String,
    target_os: String,
    debug_assertions: bool,
    double_precision: bool,
    disable_simd: bool,
    validate: bool,
    is_docsrs: bool,
    skip_cc: bool,
    force_bindgen: bool,
    #[cfg(feature = "bindgen")]
    write_bindings: Option<PathBuf>,
}

impl NativeConfig {
    fn from_env() -> Self {
        let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
        let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
        let debug_assertions = env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_some();

        Self {
            manifest_dir: PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()),
            out_dir: PathBuf::from(env::var("OUT_DIR").unwrap()),
            target_arch,
            target_os,
            debug_assertions,
            double_precision: cfg!(feature = "double-precision"),
            disable_simd: cfg!(feature = "disable-simd"),
            validate: cfg!(feature = "validate"),
            is_docsrs: env::var_os("DOCS_RS").is_some()
                || env::var_os("CARGO_CFG_DOCSRS").is_some(),
            skip_cc: parse_bool_env("BOXDDD_SYS_SKIP_CC"),
            force_bindgen: parse_bool_env("BOXDDD_SYS_FORCE_BINDGEN"),
            #[cfg(feature = "bindgen")]
            write_bindings: env::var_os("BOXDDD_SYS_WRITE_BINDINGS")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from),
        }
    }

    fn box3d_root(&self) -> PathBuf {
        self.manifest_dir.join("third-party").join("box3d")
    }

    fn pregenerated_bindings(&self) -> PathBuf {
        let file = if self.double_precision {
            "bindings_pregenerated_double.rs"
        } else {
            "bindings_pregenerated.rs"
        };
        self.manifest_dir.join("src").join(file)
    }

    /// Upstream `base.h` enables `B3_ENABLE_VALIDATION` only when `BOX3D_VALIDATE` is set AND
    /// `NDEBUG` is NOT defined. Keep `NDEBUG` unset whenever `validate` or `debug_assertions` is on.
    fn define_ndebug(&self) -> bool {
        !self.debug_assertions && !self.validate
    }

    fn is_wasm32(&self) -> bool {
        self.target_arch == "wasm32"
    }
}

fn parse_bool_env(key: &str) -> bool {
    match env::var(key) {
        Ok(v) => matches!(
            v.as_str(),
            "1" | "true" | "yes" | "on" | "TRUE" | "YES" | "ON"
        ),
        Err(_) => false,
    }
}

fn write_if_changed(path: &Path, content: &[u8]) {
    if matches!(fs::read(path), Ok(existing) if existing == content) {
        return;
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap_or_else(|err| {
            panic!("failed to create directory {}: {err}", parent.display());
        });
    }
    fs::write(path, content).unwrap_or_else(|err| {
        panic!("failed to write {}: {err}", path.display());
    });
}

fn main() {
    println!("cargo:rustc-check-cfg=cfg(has_pregenerated)");
    println!("cargo:rustc-check-cfg=cfg(force_bindgen)");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build");
    println!("cargo:rerun-if-changed=third-party/box3d/include");
    println!("cargo:rerun-if-changed=third-party/box3d/src");
    println!("cargo:rerun-if-env-changed=BOXDDD_SYS_SKIP_CC");
    println!("cargo:rerun-if-env-changed=BOXDDD_SYS_FORCE_BINDGEN");
    println!("cargo:rerun-if-env-changed=BOXDDD_SYS_WRITE_BINDINGS");
    println!("cargo:rerun-if-env-changed=BOXDDD_SYS_LINK_LIB");
    println!("cargo:rerun-if-env-changed=BOXDDD_SYS_LINK_SEARCH");
    println!("cargo:rerun-if-env-changed=WASI_SYSROOT");
    println!("cargo:rerun-if-env-changed=WASI_SDK_PATH");
    println!("cargo:rerun-if-env-changed=DOCS_RS");
    println!("cargo:rerun-if-env-changed=CARGO_CFG_DOCSRS");

    let config = NativeConfig::from_env();

    println!(
        "cargo:rustc-env=BOXDDD_SYS_DOUBLE_PRECISION={}",
        if config.double_precision { "1" } else { "0" }
    );
    println!(
        "cargo:rustc-env=BOXDDD_SYS_VALIDATION_ENABLED={}",
        if config.validate { "1" } else { "0" }
    );
    println!(
        "cargo:rustc-env=BOXDDD_SYS_SIMD_DISABLED={}",
        if config.disable_simd { "1" } else { "0" }
    );
    println!(
        "cargo:rustc-env=BOXDDD_SYS_NDEBUG={}",
        if config.define_ndebug() { "1" } else { "0" }
    );
    println!(
        "cargo:rustc-env=BOXDDD_SYS_TARGET={}",
        env::var("TARGET").unwrap_or_default()
    );
    println!(
        "cargo:rustc-env=BOXDDD_SYS_HOST={}",
        env::var("HOST").unwrap_or_default()
    );

    let pregenerated = config.pregenerated_bindings();
    let has_pregenerated = pregenerated.exists();
    if config.force_bindgen {
        println!("cargo:rustc-cfg=force_bindgen");
    } else if has_pregenerated {
        println!("cargo:rustc-cfg=has_pregenerated");
    }

    if config.force_bindgen || (!has_pregenerated && !config.is_docsrs) {
        #[cfg(feature = "bindgen")]
        generate_bindings(&config);
        #[cfg(not(feature = "bindgen"))]
        {
            if config.force_bindgen {
                panic!("BOXDDD_SYS_FORCE_BINDGEN=1 requires the `bindgen` feature");
            }
            panic!(
                "pregenerated Box3D bindings are missing at {}; enable `bindgen` or run `cargo run -p xtask -- bindgen`",
                pregenerated.display()
            );
        }
    }

    if config.is_docsrs || config.skip_cc {
        return;
    }

    if config.is_wasm32() && config.target_os != "wasi" {
        println!(
            "cargo:warning=boxddd-sys skips native C build on wasm32-unknown-unknown (use wasm32-wasip1 for C-backed WASM)"
        );
        return;
    }

    if !cfg!(feature = "build-from-source") {
        emit_external_link_directives(&config);
        return;
    }

    build_box3d_from_source(&config);
}

fn emit_external_link_directives(config: &NativeConfig) {
    if let Ok(path) = env::var("BOXDDD_SYS_LINK_SEARCH")
        && !path.is_empty()
    {
        println!("cargo:rustc-link-search=native={path}");
    }

    let lib = env::var("BOXDDD_SYS_LINK_LIB").unwrap_or_else(|_| "box3d".into());
    if !lib.is_empty() {
        println!("cargo:rustc-link-lib={lib}");
    }

    if config.target_os == "linux" {
        println!("cargo:rustc-link-lib=pthread");
        println!("cargo:rustc-link-lib=m");
    }
}

#[cfg(feature = "bindgen")]
fn generate_bindings(config: &NativeConfig) {
    let include_root = config.box3d_root().join("include");
    let header = include_root.join("box3d").join("box3d.h");
    assert!(
        header.is_file(),
        "Box3D submodule header missing at {}; run `git submodule update --init --recursive`",
        header.display()
    );

    let mut builder = bindgen::Builder::default()
        .header(header.to_string_lossy())
        .parse_callbacks(Box::new(bindgen::CargoCallbacks::new()))
        .formatter(bindgen::Formatter::Prettyplease)
        .clang_args(["-x", "c", "-std=c17"])
        .clang_arg(format!("-I{}", include_root.display()))
        .allowlist_function("b3.*")
        .allowlist_type("b3.*")
        .allowlist_var("B3_.*")
        .blocklist_item("^B3_DEFAULT_CATEGORY_BITS$")
        .blocklist_item("^B3_DEFAULT_MASK_BITS$")
        // Depends on build-time BOX3D_VALIDATE + NDEBUG; exposed via boxddd_sys::COMPILED_VALIDATION_ENABLED.
        .blocklist_item("^B3_ENABLE_VALIDATION$")
        // Omitted from C object files when NDEBUG is defined; internal assertion hook only.
        .blocklist_function("^b3InternalAssert$")
        // Declared by the public header but never defined by Box3D.
        .blocklist_function("^b3World_DumpShapeBounds$")
        .raw_line("pub const B3_DEFAULT_CATEGORY_BITS: u64 = u64::MAX;")
        .raw_line("pub const B3_DEFAULT_MASK_BITS: u64 = u64::MAX;")
        .layout_tests(false);

    if config.double_precision {
        builder = builder
            .clang_arg("-DBOX3D_DOUBLE_PRECISION")
            .blocklist_function("^b3CreateWorldDoublePrecision$")
            .raw_line(
                "unsafe extern \"C\" {\n    pub fn b3CreateWorldDoublePrecision(\n        def: *const b3WorldDef,\n    ) -> b3WorldId;\n}",
            );
    }

    let bindings = builder
        .generate()
        .expect("failed to generate Box3D bindings");
    let rendered = bindings.to_string();

    write_if_changed(&config.out_dir.join("bindings.rs"), rendered.as_bytes());
    if let Some(dest) = &config.write_bindings {
        write_if_changed(dest, rendered.as_bytes());
    }
}

fn collect_src_files(src_dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(src_dir)
        .unwrap_or_else(|err| {
            panic!(
                "Box3D submodule sources missing at {} ({err}); run `git submodule update --init --recursive`",
                src_dir.display()
            )
        })
        .filter_map(|entry| {
            let entry = entry.unwrap_or_else(|err| {
                panic!(
                    "failed to read entry in Box3D source directory {}: {err}",
                    src_dir.display()
                )
            });
            let path = entry.path();
            let ext = path.extension().and_then(|e| e.to_str())?;
            matches!(ext, "c" | "h" | "inl").then_some(path)
        })
        .collect();
    files.sort();
    assert!(
        files
            .iter()
            .any(|p| p.extension().and_then(|e| e.to_str()) == Some("c")),
        "no Box3D C sources found in {}; run `git submodule update --init --recursive`",
        src_dir.display()
    );
    files
}

fn stage_source_file(
    original: &Path,
    staged_dir: &Path,
    prepare: Option<overlay::PrepareOverlay>,
) -> PathBuf {
    let output = staged_dir.join(original.file_name().unwrap());
    if let Some(prepare) = prepare {
        let source = fs::read_to_string(original)
            .unwrap_or_else(|err| panic!("failed to read {}: {err}", original.display()));
        write_if_changed(&output, prepare(original, &source).as_bytes());
    } else {
        let bytes = fs::read(original)
            .unwrap_or_else(|err| panic!("failed to read {}: {err}", original.display()));
        write_if_changed(&output, &bytes);
    }
    output
}

fn configure_common_cc(
    build: &mut cc::Build,
    config: &NativeConfig,
    include_dir: &Path,
    src_dir: &Path,
) {
    build.include(include_dir);
    build.include(src_dir);
    build.warnings(false);

    let compiler = build.get_compiler();
    if compiler.is_like_msvc() {
        let use_static_crt = env::var("CARGO_CFG_TARGET_FEATURE")
            .unwrap_or_default()
            .split(',')
            .any(|feature| feature == "crt-static");
        build.static_crt(use_static_crt);
        build.flag_if_supported("/std:c17");
        if compiler.is_like_clang_cl() {
            // clang-cl defaults to FP contraction on and ignores GNU -ffp-contract=off
            build.flag_if_supported("/clang:-ffp-contract=off");
        }
    } else {
        build.flag_if_supported("-std=c17");
        build.flag_if_supported("-ffp-contract=off");
        if config.target_os == "linux" {
            build.define("_POSIX_C_SOURCE", Some("199309L"));
            build.flag_if_supported("-pthread");
        }
        if config.is_wasm32() && config.target_os == "wasi" {
            configure_wasi_sysroot(build);
        }
    }

    if config.define_ndebug() {
        build.define("NDEBUG", None);
    }
    if config.disable_simd {
        build.define("BOX3D_DISABLE_SIMD", None);
    }
    if config.validate {
        build.define("BOX3D_VALIDATE", None);
    }
    if config.double_precision {
        build.define("BOX3D_DOUBLE_PRECISION", None);
    }
}

// These private types have no header. Compile their actual declarations with
// the probe so pointer widths, padding and future layout changes are reflected.
fn private_layouts(src: &Path, file: &str, first: &str, last: &str) -> String {
    let path = src.join(file);
    let source = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
    for marker in [first, last] {
        assert_eq!(
            source.matches(marker).count(),
            1,
            "{}: expected one {marker}",
            path.display()
        );
    }
    let start = source.find(first).unwrap();
    let end = source.find(last).unwrap() + last.len();
    source[start..end].to_owned()
}

fn build_box3d_from_source(config: &NativeConfig) {
    let box3d_root = config.box3d_root();
    let box3d_include = box3d_root.join("include");
    let box3d_src = box3d_root.join("src");
    let staged_src = config.out_dir.join("box3d_src");
    let src_files = collect_src_files(&box3d_src);

    let mut main_build = cc::Build::new();
    configure_common_cc(&mut main_build, config, &box3d_include, &staged_src);

    let compiler = main_build.get_compiler();
    let msvc_separate_wide8 = compiler.is_like_msvc()
        && !compiler.is_like_clang_cl()
        && !config.disable_simd
        && matches!(config.target_arch.as_str(), "x86" | "x86_64");

    let layouts_header = staged_src.join("boxddd_private_layouts.h");
    let probe = staged_src.join("boxddd_abi_probe.c");
    let mut expected_names = std::collections::HashSet::with_capacity(src_files.len() + 2);
    for path in &src_files {
        expected_names.insert(path.file_name().unwrap().to_os_string());
    }
    expected_names.insert(layouts_header.file_name().unwrap().to_os_string());
    expected_names.insert(probe.file_name().unwrap().to_os_string());
    if staged_src.exists() {
        let entries = fs::read_dir(&staged_src).unwrap_or_else(|err| {
            panic!(
                "failed to list staged Box3D source directory {}: {err}",
                staged_src.display()
            )
        });
        for entry in entries {
            let entry = entry.unwrap_or_else(|err| {
                panic!(
                    "failed to read entry in staged Box3D source directory {}: {err}",
                    staged_src.display()
                )
            });
            if !expected_names.contains(&entry.file_name()) {
                let stale = entry.path();
                let res = if stale.is_dir() {
                    fs::remove_dir_all(&stale)
                } else {
                    fs::remove_file(&stale)
                };
                res.unwrap_or_else(|err| {
                    panic!(
                        "failed to remove stale staged Box3D entry {}: {err}",
                        stale.display()
                    )
                });
            }
        }
    }

    let mut wide8_path: Option<PathBuf> = None;
    let mut applied_overlays = Vec::new();
    for path in src_files {
        let name = path.file_name().and_then(|n| n.to_str());
        let is_c = path.extension().and_then(|e| e.to_str()) == Some("c");
        let overlay = name
            .and_then(|file| overlay::OVERLAYS.iter().find(|&&(entry, _)| entry == file))
            .copied();
        if let Some((overlay_name, _)) = overlay {
            applied_overlays.push(overlay_name);
        }
        let staged = stage_source_file(&path, &staged_src, overlay.map(|(_, prepare)| prepare));
        if !is_c {
            continue;
        }
        if name == Some("wide8.c") && msvc_separate_wide8 {
            wide8_path = Some(staged);
            continue;
        }
        main_build.file(staged);
    }
    let missing_overlays: Vec<_> = overlay::OVERLAYS
        .iter()
        .map(|&(name, _)| name)
        .filter(|name| !applied_overlays.contains(name))
        .collect();
    assert!(
        missing_overlays.is_empty(),
        "expected Box3D overlay targets missing from {}: {missing_overlays:?}",
        box3d_src.display()
    );

    // Embed Cargo's expectations independently of CFLAGS, then compile the probe
    // alongside the engine with the same target compiler and options.
    let layouts = format!(
        "{}\n{}\n",
        private_layouts(
            &box3d_src,
            "hull.c",
            "typedef struct b3QHListNode",
            "} b3QHVertex;"
        ),
        private_layouts(
            &box3d_src,
            "compound.c",
            "typedef struct b3HullInstance",
            "} b3MeshInstance;"
        ),
    );
    write_if_changed(&layouts_header, layouts.as_bytes());
    let source = format!(
        "#define BOXDDD_EXPECT_DOUBLE {}\n\
         #define BOXDDD_EXPECT_VALIDATION {}\n\
         #define BOXDDD_EXPECT_DEBUG {}\n{}",
        u8::from(config.double_precision),
        u8::from(config.validate),
        u8::from(!config.define_ndebug()),
        include_str!("build/abi_probe.c"),
    );
    write_if_changed(&probe, source.as_bytes());
    main_build.file(probe);
    main_build.compile("box3d");

    if let Some(wide8) = wide8_path {
        let mut avx2_build = cc::Build::new();
        configure_common_cc(&mut avx2_build, config, &box3d_include, &staged_src);
        avx2_build.flag("/arch:AVX2");
        avx2_build.file(wide8);
        avx2_build.compile("box3d_wide8");
    }

    if config.target_os == "linux" {
        println!("cargo:rustc-link-lib=pthread");
        println!("cargo:rustc-link-lib=m");
    }
}

fn configure_wasi_sysroot(build: &mut cc::Build) {
    let sysroot = env::var_os("WASI_SYSROOT")
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("WASI_SDK_PATH").map(|path| PathBuf::from(path).join("share/wasi-sysroot"))
        })
        .unwrap_or_else(|| {
            panic!(
                "wasm32-wasip1 builds require WASI_SYSROOT or WASI_SDK_PATH so clang can find WASI libc headers"
            )
        });

    let has_libc_headers = sysroot.join("include").join("math.h").exists()
        || sysroot
            .join("include")
            .join("wasm32-wasi")
            .join("math.h")
            .exists();
    assert!(
        has_libc_headers,
        "WASI sysroot at {} does not contain WASI libc headers",
        sysroot.display()
    );

    build.flag(format!("--sysroot={}", sysroot.display()));
}
