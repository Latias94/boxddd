# boxddd-sys

`boxddd-sys` 0.5.0 exposes the raw [Box3D C API](https://github.com/erincatto/box3d) through
`boxddd_sys::ffi`. Most applications should start with the [safe Rust API](https://docs.rs/boxddd).
Raw callers must keep pointers and callback contexts alive, validate native IDs and prevent Rust
panics from crossing the C boundary.

## Build from source

Install Rust 1.98 or later and a C17 compiler. A crates.io package includes the C sources,
headers and pregenerated bindings for both precisions. In a Git checkout, run the following
from the workspace root.

```sh
git submodule update --init --recursive
cargo build --locked -p boxddd-sys
```

[build.rs](build.rs) compiles the pinned [Box3D revision](https://github.com/erincatto/box3d/commit/804557eb957ae77454c33f09b34a23bd4ffb0708)
with `cc`. On x86 and x86-64 with MSVC, only `wide8.c` needs `/arch:AVX2` when SIMD is enabled.
The build patches copies of C sources in `OUT_DIR`. These patches guard the continuous collision
callback, avoid a Windows thread-name race, preserve far-field sensor precision, clip height-field
queries and casts, initialize replay hits and check recording and mesh storage limits. A missing
or ambiguous patch target fails the build. The submodule stays clean.

If a recording exceeds the signed buffer limit or a record exceeds the 24-bit payload limit,
`b3Recording_GetSize` returns `-1`. Discard that capture before using its data.

`boxddd_sys::create_world` selects the world constructor for the active precision. The native
build checks the ABI and recording format at compile time. `boxddd_sys::native_abi()` reports
allocation sizes, recording constants and per-meter coefficients without reading the mutable
length scale. Pass your configured units per meter to `linear_slop`, `speculative_distance`,
`aabb_margin` and `huge` to obtain scaled lengths.

| Feature | Effect |
| --- | --- |
| `build-from-source` (default) | Compile Box3D as part of the Cargo build. |
| `double-precision` | Define `BOX3D_DOUBLE_PRECISION` and select the matching position ABI. |
| `disable-simd` | Define `BOX3D_DISABLE_SIMD` for scalar execution. |
| `validate` | Define `BOX3D_VALIDATE` and leave `NDEBUG` unset. |
| `bindgen` | Allow generation when bindings are missing or `BOXDDD_SYS_FORCE_BINDGEN=1` is set. |

With default features disabled, supply a matching native library. `BOXDDD_SYS_LINK_SEARCH` adds
a library directory and `BOXDDD_SYS_LINK_LIB` selects the library (default `box3d`). Match the
header revision and precision exactly. `COMPILED_DOUBLE_PRECISION`, `COMPILED_SIMD_DISABLED`
and `COMPILED_VALIDATION_ENABLED` describe the Rust build's feature selections. With an external
library, `native_abi()` uses conservative estimates for private allocation sizes.

For `wasm32-wasip1`, point `CC_wasm32_wasip1` at the WASI SDK's Clang and set `WASI_SDK_PATH`
or `WASI_SYSROOT` so it can find libc headers. The build skips C compilation for `wasm32-unknown-unknown`.

## Update the bindings

Install LLVM and libclang for regeneration. Set `LIBCLANG_PATH` to the directory containing the
shared library if automatic discovery fails. The workspace helper processes both precisions.

```sh
cargo run --locked -p xtask -- bindgen --check
# After an intentional upstream update, regenerate and review both Rust files.
cargo run --locked -p xtask -- bindgen
```

The [ABI tests](tests/abi.rs) compare C and Rust sizes, alignments, offsets and mesh bitfields
on native hosts. They also exercise world creation, pull-model stepping and continuous collision
with a null pre-solve callback.
