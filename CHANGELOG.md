# Changelog

## [0.5.0] - 2026-12-21

The 0.5.0 rebirth moves all three crates to Rust 1.98 and adopts the latest pinned Box3D API.

### Breaking changes

- `boxddd-sys` replaces the patched source snapshot with a clean [erincatto/box3d submodule](https://github.com/erincatto/box3d/commit/804557eb957ae77454c33f09b34a23bd4ffb0708).
  Raw callers must update to the refreshed C layouts and task API. Rebuild external libraries for
  the matching revision and precision.
- `boxddd` simplifies `Foundation` around the process length scale, consolidates world state in
  `WorldStorage` and replaces task callbacks with `World::step_with_tasks` for pull-model scheduling.
  `World::step` now returns `Result<StepOutcome>`. Use `step(dt, substeps)?.into_result()?` to
  propagate both input and post-step errors. The joint API now covers 13 types, including
  mover, pogo, motion lock and tire. `DebugAssetStore` manages reusable debug geometry.
- `bevy_boxddd` moves to Bevy 0.20 and reconciles ECS state in `FixedUpdate`. Its optional
  features are `debug-gizmos`, plus `validate` and `double-precision` (forwarded to `boxddd`).
  The core `glam` integration targets glam 0.34.
- Removed the legacy browser runtime and example-only feature switches. The WebAssembly smoke
  test links the C engine for `wasm32-wasip1` and runs under Wasmtime.

### Build and release

- `NativeConfig` centralizes C build options. MSVC isolates AVX2 in `wide8.c` and the build applies
  surgical build-time C overlays hermetically in `OUT_DIR`, keeping upstream sources untouched.
- Added a native C/Rust ABI probe and binding checks for both precisions. CI separates formatting,
  documentation, packaging and MSRV checks from cross-platform nextest runs.
- Releases verify a clean tagged checkout, publish in dependency order with crates.io OIDC Trusted
  Publishing and generate GitHub release notes. Reruns skip versions already visible on crates.io.

## [0.4.0] - 2026-08-04

Introduced explicit `Foundation` initialization, exclusive replay and transactional native creation.
Independent worlds gained concurrent stepping.

## [0.3.0] - 2026-07-29

Adopted Rust-owned definitions, owner-scoped IDs, fallible operations and panic containment for
callbacks. `RecordingSession` made recording lifetimes explicit.

## [0.2.0] - 2026-07-06

Added persistent debug geometry, profiling examples and Bevy testbed scenes for queries,
materials and diagnostics.

## [0.1.0] - 2026-07-04

First release of the raw Box3D bindings, safe Rust API and Bevy integration.
