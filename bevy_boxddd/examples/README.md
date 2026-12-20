# bevy_boxddd Examples

Run examples from the workspace root with `cargo run -p bevy_boxddd --example <name>`.

These examples are native desktop teaching apps. They use Bevy windows, cameras, lights, and simple meshes so users can see how `boxddd` bodies, shapes, joints, events, queries, debug draw, and picking fit into a real Bevy app.

Every example passes `FoundationConfig::default()` to
`BoxdddPhysicsPlugin::new` explicitly. The first plugin freezes the
process-wide Foundation configuration; additional Apps may use the same
configuration and own independent Worlds, while conflicting configurations are
reported through `BoxdddErrorMessage`. The constructor uses default per-App
physics settings; examples that customize them chain `with_settings`.

## Start Here

```bash
cargo run -p bevy_boxddd --example falling_stack_3d
cargo run -p bevy_boxddd --example advanced_colliders_3d
cargo run -p bevy_boxddd --example joint_gallery_3d
cargo run -p bevy_boxddd --features debug-gizmos --example testbed_3d
```

On Windows, examples default to DX12. Set `WGPU_BACKEND=vulkan` only when you intentionally want to test Vulkan.

## Catalog

| Example | Command | Teaches |
|---|---|---|
| Falling stack | `cargo run -p bevy_boxddd --example falling_stack_3d` | Dynamic rigid bodies, static floor, transform sync |
| Advanced colliders | `cargo run -p bevy_boxddd --example advanced_colliders_3d` | Static mesh, height-field, compound, sphere, and hull-backed colliders |
| Joint gallery | `cargo run -p bevy_boxddd --example joint_gallery_3d` | Declarative Bevy joint authoring with visible connected bodies |
| Contact messages | `cargo run -p bevy_boxddd --example contact_messages_3d` | Bevy messages for contact begin/end/hit events |
| Debug gizmos | `cargo run -p bevy_boxddd --example debug_gizmos_3d` | App-authored collider gizmos without Box3D debug draw collection |
| Debug draw overlay | `cargo run -p bevy_boxddd --features debug-gizmos --example debug_draw_overlay_3d` | Box3D debug draw commands rendered through Bevy `Gizmos` |
| Physics picking | `cargo run -p bevy_boxddd --example physics_picking_3d` | Camera cursor rays resolved through Box3D queries |
| Testbed | `cargo run -p bevy_boxddd --features debug-gizmos --example testbed_3d` | Switchable scene browser with egui controls, picking, debug draw, stats, and representative Box3D sample concepts |

## Testbed Scenes

The testbed is the primary visual learning surface. Use the left panel to switch scenes and adjust pause, single-step, gravity, solver rate, substeps, sleeping, warm starting, continuous collision, and debug draw presets.

Current official-parity scenes: Falling Stack, Advanced Colliders, Body Controls, Continuous Collision, Character Mover, Materials, Joints, Contacts And Sensors, Ray Picking, Debug Draw, Domino Run, Arch Stack, Wind Field, and Ragdoll Chain.

Current boxddd showcase entries: Query Lab, Debug Draw Inspector, Material Lab, and Stats Dashboard. They include live egui controls for Box3D ray casts, AABB overlaps, shape casts, mover casts, debug draw frame inspection, native shape material tuning, and runtime counters/profile snapshots, and are not counted as official Box3D sample ports. Browser Query Lab entries label unbridged provider-mode visitor queries as unavailable instead of reporting misleading zero-hit results. The Pages testbed uses the `box3d-sys-v2` provider at bridge revision 2; unsupported callback surfaces are reported as `Error::UnsupportedOnWasm`.

The static demo hub at <https://frankorz.com/boxddd/> mirrors this scene registry.

## Headless Validation

CI validates the scene registry without opening a GPU window:

```bash
cargo nextest run -p bevy_boxddd --test testbed
```

Compile the visible examples locally with:

```bash
cargo check -p bevy_boxddd --examples
cargo check -p bevy_boxddd --features debug-gizmos --example debug_draw_overlay_3d
cargo check -p bevy_boxddd --example physics_picking_3d
cargo check -p bevy_boxddd --features debug-gizmos --example testbed_3d
```
