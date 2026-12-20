use std::env;
use std::fs;
use std::path::{Path, PathBuf};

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
        emit_external_link_directives();
        return;
    }

    build_box3d_from_source(&config);
}

fn emit_external_link_directives() {
    if let Ok(path) = env::var("BOXDDD_SYS_LINK_SEARCH")
        && !path.is_empty()
    {
        println!("cargo:rustc-link-search=native={path}");
    }

    let lib = env::var("BOXDDD_SYS_LINK_LIB").unwrap_or_else(|_| "box3d".into());
    if !lib.is_empty() {
        println!("cargo:rustc-link-lib={lib}");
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

fn collect_c_sources(src_dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(src_dir)
        .unwrap_or_else(|err| {
            panic!(
                "Box3D submodule sources missing at {} ({err}); run `git submodule update --init --recursive`",
                src_dir.display()
            )
        })
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension().and_then(|e| e.to_str()) == Some("c")).then_some(path)
        })
        .collect();
    files.sort();
    assert!(
        !files.is_empty(),
        "no Box3D C sources found in {}; run `git submodule update --init --recursive`",
        src_dir.display()
    );
    files
}

/// Upstream `src/solver.c` currently invokes `world->preSolveFcn(...)` in CCD without checking
/// `world->preSolveFcn != NULL` (unlike discrete contacts in `src/contact.c`). Keep the git
/// submodule untouched by compiling a guarded copy in `OUT_DIR` until upstream merges the check.
fn prepare_solver_c(original: &Path, out_dir: &Path) -> PathBuf {
    let source = fs::read_to_string(original)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", original.display()));
    if source.contains("world->preSolveFcn != NULL") || source.contains("world->preSolveFcn &&") {
        return original.to_path_buf();
    }

    let needle = "if ( didHit && ( ( shape->flags & b3_enablePreSolveEvents ) || ( fastShape->flags & b3_enablePreSolveEvents ) ) )";
    let replacement = "if ( didHit && world->preSolveFcn != NULL && ( ( shape->flags & b3_enablePreSolveEvents ) || ( fastShape->flags & b3_enablePreSolveEvents ) ) )";
    if !source.contains(needle) {
        return original.to_path_buf();
    }

    let patched = source.replacen(needle, replacement, 1);
    let out_path = out_dir.join("solver_pre_solve_guarded.c");
    write_if_changed(&out_path, patched.as_bytes());
    out_path
}

/// Upstream `src/timer.c` caches `SetThreadDescription` in unsynchronized `static` variables
/// (`pfn` and `resolved`) initialized lazily from worker threads on Windows, which is a C data
/// race when spawning multiple workers. Compile a race-free local-lookup copy in `OUT_DIR` while
/// keeping the git submodule clean until upstream fixes it.
fn prepare_timer_c(original: &Path, out_dir: &Path) -> PathBuf {
    let source = fs::read_to_string(original)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", original.display()));
    let needle = "\tstatic b3SetThreadDescriptionFn pfn = NULL;\n\tstatic int resolved = 0;\n\n\tif ( resolved == 0 )";
    if !source.contains(needle) {
        return original.to_path_buf();
    }
    let replacement =
        "\tb3SetThreadDescriptionFn pfn = NULL;\n\tint resolved = 0;\n\n\tif ( resolved == 0 )";
    let patched = source.replacen(needle, replacement, 1);
    let out_path = out_dir.join("timer_win_thread_name_safe.c");
    write_if_changed(&out_path, patched.as_bytes());
    out_path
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

fn build_box3d_from_source(config: &NativeConfig) {
    let box3d_root = config.box3d_root();
    let box3d_include = box3d_root.join("include");
    let box3d_src = box3d_root.join("src");
    let sources = collect_c_sources(&box3d_src);

    let mut main_build = cc::Build::new();
    configure_common_cc(&mut main_build, config, &box3d_include, &box3d_src);

    let compiler = main_build.get_compiler();
    let msvc_separate_wide8 = compiler.is_like_msvc()
        && !compiler.is_like_clang_cl()
        && !config.disable_simd
        && matches!(config.target_arch.as_str(), "x86" | "x86_64");

    let mut wide8_path: Option<PathBuf> = None;
    for path in sources {
        match path.file_name().and_then(|n| n.to_str()) {
            Some("solver.c") => {
                main_build.file(prepare_solver_c(&path, &config.out_dir));
            }
            Some("timer.c") => {
                main_build.file(prepare_timer_c(&path, &config.out_dir));
            }
            Some("wide8.c") if msvc_separate_wide8 => {
                wide8_path = Some(path);
            }
            _ => {
                main_build.file(path);
            }
        }
    }

    main_build.compile("box3d");

    if let Some(wide8) = wide8_path {
        let mut avx2_build = cc::Build::new();
        configure_common_cc(&mut avx2_build, config, &box3d_include, &box3d_src);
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
