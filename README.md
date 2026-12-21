# boxddd

[![CI](https://github.com/Latias94/boxddd/actions/workflows/ci.yml/badge.svg)](https://github.com/Latias94/boxddd/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/boxddd.svg)](https://crates.io/crates/boxddd)
[![API](https://docs.rs/boxddd/badge.svg)](https://docs.rs/boxddd)

`boxddd` brings [Erin Catto's Box3D](https://github.com/erincatto/box3d) rigid-body simulator to Rust.
Use the safe API to own a simulation loop, or let Bevy drive it from ECS components.
Version **0.5.0** requires Rust **1.98** and a C17 compiler.

| Crate | Use it for |
| --- | --- |
| [`boxddd`](https://docs.rs/boxddd) | Worlds, shapes, 13 joint types, spatial queries, events, debug drawing and recording |
| [`bevy_boxddd`](bevy_boxddd/README.md) | Bevy 0.20 components, fixed-step simulation, messages and optional gizmos |
| [`boxddd-sys`](boxddd-sys/README.md) | Raw C bindings and the Box3D source build |

## Drop a cube

```sh
cargo add boxddd@0.5.0
```

Create a world with default gravity, attach a cube to a dynamic body and simulate half a second.
Each call to `step` advances one tick with four solver substeps.

```rust
use boxddd::{BodyType, BoxHull, Foundation};

fn main() -> boxddd::Result<()> {
    let foundation = Foundation::initialize_default()?;
    let mut world = foundation.create_world(foundation.world_def())?;
    let body = world.create_body(
        foundation
            .body_def_builder()
            .body_type(BodyType::Dynamic)
            .position([0.0, 4.0, 0.0])
            .build(),
    )?;
    world.create_hull_shape(body, &foundation.shape_def(), &BoxHull::cube(0.5)?)?;

    for _ in 0..30 {
        world.step(1.0 / 60.0, 4)?.into_result()?;
    }
    println!("height = {}", world.body_position(body)?.y);
    Ok(())
}
```

`step` returns a `StepOutcome` once the simulation advances. The example uses `into_result()`
to propagate any post-step error. Inspect `post_step_error()` first if you need to publish the
advanced state even when a callback fails.

`Foundation` fixes the length scale for the process. Keep each `World` on its owning thread.
Body, shape and joint IDs belong to the world that issued them. Read events after stepping and
copy any data you need to keep across ticks. See [Architecture](ARCHITECTURE.md) for lifetimes,
stepping and the C boundary.

## Features

The safe crate has no default features. Its `boxddd-sys` dependency compiles the bundled C sources
with pregenerated bindings. Normal builds need neither CMake nor libclang.

| `boxddd` feature | Effect |
| --- | --- |
| `double-precision` | Use `f64` world positions. Local vectors and rotations still use `f32`. |
| `disable-simd` | Compile the scalar Box3D implementation. |
| `validate` | Enable native validation, including in optimized builds. |
| `serde` | Serialize and deserialize supported Rust value types. |
| `mint`, `glam`, `nalgebra` | Enable conversions for mint 0.5, glam 0.34 or nalgebra 0.35. |

The Bevy plugin has no default features. See the [Bevy guide](bevy_boxddd/README.md) for setup and examples.

| `bevy_boxddd` feature | Effect |
| --- | --- |
| `debug-gizmos` | Enable Bevy gizmo rendering for physics debug draw commands. |
| `validate` | Forward `boxddd/validate` to enable native validation in optimized builds. |
| `double-precision` | Forward `boxddd/double-precision` for `f64` world positions. Bevy transforms still use `f32`. |

## Run the examples

A Git checkout needs the pinned Box3D submodule. The published crate includes the C sources.

```sh
git clone --recurse-submodules https://github.com/Latias94/boxddd.git
cd boxddd
cargo run --locked -p boxddd --example hello_world
cargo run --locked -p boxddd --example events
cargo run --locked -p boxddd --features glam --example glam_interop
cargo run --locked -p bevy_boxddd --example falling_stack_3d
```

[CI](.github/workflows/ci.yml) runs native tests on Linux, Windows and macOS. It also builds the
C-backed `wasm32-wasip1` smoke example and runs it under Wasmtime in both precisions.
For an existing checkout, run `git submodule update --init --recursive` after switching revisions.

[Release notes](CHANGELOG.md) · [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE)
