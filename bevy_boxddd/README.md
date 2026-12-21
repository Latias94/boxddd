# bevy_boxddd

`bevy_boxddd` 0.5.0 integrates [Box3D](https://github.com/erincatto/box3d) with **Bevy 0.20**.
The plugin reconciles ECS components with a physics world in `FixedUpdate`.
Build with Rust 1.98 or later and a C17 compiler.

```sh
cargo add bevy@0.20 bevy_boxddd@0.5.0
```

## Spawn a floor and a falling cube

This example creates a physics scene without rendering. The [falling stack](examples/falling_stack_3d.rs)
adds meshes, lighting and a camera.

```rust
use bevy::prelude::*;
use bevy_boxddd::prelude::*;

fn main() {
    App::new()
        .add_plugins(MinimalPlugins)
        .add_plugins(BoxdddPhysicsPlugin::new(FoundationConfig::default()))
        .add_systems(Startup, setup)
        .run();
}

fn setup(mut commands: Commands) {
    commands.spawn((
        RigidBody::Static,
        Collider::cuboid(8.0, 0.25, 8.0),
        Transform::from_xyz(0.0, -0.25, 0.0),
    ));
    commands.spawn((
        RigidBody::Dynamic,
        Collider::cube(0.5),
        Transform::from_xyz(0.0, 4.0, 0.0),
    ));
}
```

`Collider::cuboid` takes half-extents. The floor's top is at `y = 0` and the cube is one unit wide.
Use `BoxdddPhysicsPlugin::with_settings` to customize `BoxdddPhysicsSettings`. The defaults use
60 ticks per second and four solver substeps per tick. Set `fixed_timestep_seconds` to `None`
to keep your app's existing fixed clock.

## Work with the simulation

- Author bodies with `RigidBody`, `Collider` and `PhysicsMaterial`. Use `Joint` and `JointTarget`
  to connect bodies. The plugin maintains the mapping between entities and physics IDs.
  Read native IDs with `id()`. After replacing the physics context or destroying native
  objects directly, read the rebuilt handles after `BoxdddPhysicsSet::Reconcile`.
- Use `clone_physics_hierarchy(world, root)` to clone jointed hierarchies. It remaps all
  endpoints inside the subtree and preserves links to external entities.
- Static and kinematic bodies read `Transform` before stepping. Dynamic bodies write it after
  stepping. Override the direction per entity with `TransformSyncMode`. Ancestors of a
  rigid body need finite, uniform, positive scale. The plugin composes their local poses
  and preserves the body's own scale on write-back.
- Use `ExternalForce` for sustained input and `ExternalImpulse` for a single push.
- Read `BoxdddContactBeginMessage`, `BoxdddSensorBeginMessage` and `BoxdddBodyMoveMessage` for
  simulation results. Handle `BoxdddErrorMessage` for setup and runtime failures.
- Use `NonSend<BoxdddPhysicsContext>` on the main thread for `cast_ray`, `cast_ray_closest`
  and `overlap_aabb`. Pass owned results to background systems.

## Examples and debug drawing

Run these commands at the workspace root after `git submodule update --init --recursive`.

```sh
cargo run --locked -p bevy_boxddd --example falling_stack_3d
cargo run --locked -p bevy_boxddd --example contact_messages_3d
cargo run --locked -p bevy_boxddd --example joint_gallery_3d
cargo run --locked -p bevy_boxddd --features debug-gizmos --example debug_draw_overlay_3d
cargo run --locked -p bevy_boxddd --features debug-gizmos --example testbed_3d
```

The optional `validate` and `double-precision` features forward to `boxddd`.
To draw the overlay, enable `debug-gizmos`, set `BoxdddDebugDrawSettings::enabled` to
`true`, and add `draw_debug_gizmos` to `Update`. The [overlay example](examples/debug_draw_overlay_3d.rs)
shows how to select bounds and joints. A custom renderer can consume `BoxdddDebugDrawFrame` directly.
