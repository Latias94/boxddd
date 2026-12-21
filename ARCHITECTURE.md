# boxddd 0.5.0 architecture

The workspace publishes three crates. Dependencies point from the application toward Box3D.
A headless simulation can depend on `boxddd` alone.

| Layer | Owns | Entry point |
| --- | --- | --- |
| `bevy_boxddd` | ECS reconciliation, transform synchronization and messages | [Plugin](bevy_boxddd/src/plugin.rs) |
| `boxddd` | Safe ownership, validation, stepping and snapshots | [Public API](boxddd/src/lib.rs) |
| `boxddd-sys` | C compilation, ABI selection and raw declarations | [Native build](boxddd-sys/build.rs) |

The unpublished [xtask](xtask/src/main.rs) regenerates and checks bindings.
It stays outside the runtime dependency chain.

## From upstream C to Rust

The repository pins [erincatto/box3d at 804557e](https://github.com/erincatto/box3d/commit/804557eb957ae77454c33f09b34a23bd4ffb0708)
as a clean Git submodule at `boxddd-sys/third-party/box3d`.
A checkout needs `git submodule update --init --recursive`.
The published sys archive includes the headers, C sources, inline files and upstream license.

`NativeConfig` reads the Cargo target, build flags and environment once.
The build script sorts C translation units before passing them to `cc`.
It applies the same precision, validation and SIMD choices across translation units.

- `double-precision` changes world positions and the world creation entry point.
  Selecting the matching pregenerated Rust declarations is part of that ABI choice.
- `validate` defines `BOX3D_VALIDATE` and keeps `NDEBUG` unset so validation runs in release builds.
- MSVC on x86 and x86-64 compiles `wide8.c` separately with `/arch:AVX2` when SIMD is enabled.
  The rest of the library keeps its baseline instruction set. Clang and GCC use upstream attributes.
- Continuous collision detection can reach a null pre-solve callback.
  For the affected upstream code, the build compiles a guarded copy of `solver.c` in `OUT_DIR`.
  Recheck the match and the regression test whenever the submodule advances.

[Raw FFI](boxddd-sys/src/ffi.rs) selects one of two checked-in binding sets.
A normal source build needs a C17 compiler. Regeneration also needs libclang.
`cargo run --locked -p xtask -- bindgen --check` compares both sets against the pinned headers.

The [ABI probe](boxddd-sys/tests/abi.rs) compiles and runs a small C program when host and target match.
It compares sizes, alignments, selected field offsets and packed `b3MeshNode` words with Rust.
Runtime tests check linked precision, a world lifecycle and the missing-callback case.
These checks cover different failure modes. Matching generated text alone cannot verify C layout.

## Process and world ownership

`Foundation` is the process-wide configuration handle. It fixes the length scale before worlds
or definitions use native defaults. Repeating initialization with the same configuration is safe.
A conflicting request fails without changing the running simulation.

`World` owns one native world. `WorldStorage` groups the Rust state that must live alongside it.
This separates world-local handles and backing allocations from process configuration.

1. Build a Rust definition and validate its values and referenced IDs.
2. Prepare any backing storage that C may retain, including geometry and callback contexts.
3. Create the native object and register its ownership before returning the safe handle.
4. On failure, undo any partial creation. On destruction, retire dependent handles and release
   backing allocations only after the last native reference is gone.

A body, shape or joint ID belongs to its issuing world. A reused native slot cannot make a stale
handle valid again. An end event may identify an object that was already destroyed.
Treat that ID as event data and check liveness before attempting a world operation.

Keep a `World` on its owning thread. Independent worlds can advance on separate threads.
Pass owned snapshots or commands across threads. Never send native pointers to a renderer.
Recording keeps its backing storage alive until detachment. Replay takes exclusive process access,
so drop ordinary native owners before starting a replay player.

## Pull-model stepping

A fixed tick has a duration and a solver substep count. Increasing the substep count improves
solver resolution within the same tick. `World::step` uses Box3D's built-in driver.
`World::step_with_tasks` lets an application dispatch scoped `TaskBatch` values instead.

1. Validate the step inputs and enter the world once.
2. Call `b3World_BeginStep` to obtain the first `b3TaskBatch`.
3. Run each task once. Finish scoped work before the dispatcher returns. `joinTasks` identifies
   earlier deferred work to wait for. Never execute those tasks a second time.
4. Call `b3World_ContinueStep` after satisfying the batch. Repeat until both `count` and
   `joinCount` are zero. A batch with only joins still requires attention.
5. Commit the new contact and event state, then report any captured callback error.

The batch arrays and task contexts belong to Box3D. Never retain them past their native lifetime.
Callbacks must contain Rust panics and reject reentry into the active world.
If simulation advanced before an error surfaced, retrying the tick would advance time twice.
Both drivers return `Result<StepOutcome>`. An outer error means the step was rejected before
native entry. `StepOutcome::post_step_error` reports errors after advancement.

## Constraints and observations

All 13 joint types share the world ownership rules. Local joint frames are relative to body origins,
so a mass update can move the center of mass without moving the authored anchors.

| Use | Joint types |
| --- | --- |
| Connect or align bodies | Distance, parallel, prismatic, revolute, spherical, weld |
| Control motion or collision | Motor, motion lock, filter |
| Drive a character | Mover, pogo |
| Model a vehicle | Wheel, tire |

Queries inspect the current world. Read contact, sensor and body movement events after the tick.
Copy data that needs to survive a subsequent step or mutation into Rust-owned buffers.

Debug geometry can outlive a single frame. `DebugAssetStore` associates shape handles with owned
geometry. A renderer applies asset creation and destruction events and resolves draw commands
against that store. Clearing a frame should preserve assets that the next frame can reference.
Discard cached handles when replacing the world.

## Bevy 0.20 integration

`BoxdddPhysicsPlugin` installs a non-send `BoxdddPhysicsContext` for each app.
It maps Bevy entities to physics IDs and maps query hits and events back to entities.
Apps in the same process must agree on the Foundation configuration.

During `FixedUpdate`, the plugin runs seven ordered `BoxdddPhysicsSet` stages:

1. `Reconcile` checks ECS handles against the active registry and restores live mappings after a
   context swap. It removes orphaned bodies and their attachments, creates missing bodies, then
   applies body settings. It cleans up colliders and then joints before applying or retrying
   `RigidBody` type changes so incompatible colliders can detach first. Finally, it creates
   missing shapes and then joints.
2. `Inputs`: apply velocity, force and impulse commands, then copy Bevy-driven transforms into the world.
3. `Step`: advance the physics world once via `World::step`.
4. `Events`: publish body movement, contact and sensor messages from borrowed event views.
5. `Transforms`: write simulated transforms back to Bevy.
6. `DebugDraw`: collect enabled debug draw commands and synchronize `DebugAssetStore` updates.
7. `ReportErrors`: emit pending step or reconciliation errors through `BoxdddErrorMessage`.

Static and kinematic bodies follow Bevy by default. Dynamic bodies follow physics.
`TransformSyncMode` selects the writer per entity to avoid feedback between the two systems.
The optional `debug-gizmos` feature renders collected commands in Bevy.

## Verification and delivery

[CI](.github/workflows/ci.yml) separates Linux checks, Rust 1.98 compatibility and native tests
on Linux, Windows and macOS. The [nextest configuration](.config/nextest.toml) bounds hung tests.
The WASI job compiles Box3D with the WASI SDK and runs the smoke example under Wasmtime in both
precisions. This exercises a linked C runtime on `wasm32-wasip1`.

[Release](.github/workflows/release.yml) verifies the tagged workspace on a clean Ubuntu 24.04 runner.
The `crates.io` environment uses OIDC Trusted Publishing for all three crates. Publish the sys crate
first, wait for index visibility, then repeat for the safe crate and Bevy plugin.
The GitHub release combines the [changelog](CHANGELOG.md) entry with generated notes.
