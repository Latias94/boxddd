# boxddd 0.5.0 examples

Run these commands from the workspace root.

```sh
cargo run -p boxddd --example hello_world
cargo run -p boxddd --example task_system
cargo run -p boxddd --example recording_replay
```

## First simulation

`hello_world` drops a cube onto a floor. Start with a scale-aware definition from
`Foundation`, edit its public fields directly or use a builder, and pass the
finished value to the world for validation.

```rust
let foundation = boxddd::Foundation::initialize_default()?;
let mut world = foundation.create_world(foundation.world_def())?;
let mut def = foundation.body_def();
def.body_type = boxddd::BodyType::Dynamic;
let body = world.create_body(def)?;
world.step(1.0 / 60.0, 4)?.into_result()?;
let position = world.body(body)?.position()?;
```

`step` returns an outer error if it cannot start. After advancement, inspect
`StepOutcome::post_step_error()` before deciding how to recover. Retrying the
same frame on a callback error would advance the simulation twice.

## Choose an example

| Topic | Examples |
| --- | --- |
| Body settings, joint constraints and profiling | `body_controls`, `joints`, `stats_profile` |
| Validation and stale handles | `error_handling` |
| Event snapshots, borrowed event views and callback failures | `events`, `callbacks_and_step_outcomes` |
| Shape and terrain queries | `shape_queries`, `compound_query`, `mesh_height_field_query` |
| Contacts, distance, casts and fast bodies | `advanced_collision`, `continuous_collision` |
| Capsule movement and the standalone broad phase | `character_mover`, `dynamic_tree` |
| Thread ownership and scoped task batches | `physics_thread`, `task_system` |
| Recordings, replay and determinism | `recording_replay`, `determinism` |
| Single-worker smoke test | `wasm_smoke` |

`callbacks_and_step_outcomes` intentionally panics in a callback. Rust's panic
hook prints the panic before the wrapper contains it and runs the next step.

`physics_thread` keeps `World` on its owner thread. `task_system` moves individual
`Task` values into `std::thread::scope` and joins them before each batch returns.
For the built-in pool, set `WorldDef::worker_count` above one and call `step`.

## Optional math conversions

```sh
cargo run -p boxddd --example glam_interop --features glam
cargo run -p boxddd --example nalgebra_interop --features nalgebra
cargo run -p boxddd --example mint_interop --features mint
```
