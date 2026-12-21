use super::{physics_app, run_fixed_frames};
use bevy_app::App;
use bevy_boxddd::prelude::*;
use bevy_ecs::{hierarchy::ChildOf, message::Messages};
use bevy_math::{Quat, Vec3};
use bevy_transform::components::Transform;

fn static_sphere(app: &mut App, position: Vec3, radius: f32) -> bevy_ecs::entity::Entity {
    app.world_mut()
        .spawn((
            RigidBody::Static,
            Collider::sphere(radius),
            Transform::from_translation(position),
        ))
        .id()
}

#[test]
fn closest_ray_hit_maps_to_nearest_bevy_entity() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let near = static_sphere(&mut app, Vec3::new(0.0, 0.0, 0.0), 0.35);
    let far = static_sphere(&mut app, Vec3::new(2.0, 0.0, 0.0), 0.35);

    run_fixed_frames(&mut app, 2);

    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    let hit = cast_ray_closest(
        context,
        Vec3::new(-2.0, 0.0, 0.0),
        Vec3::new(5.0, 0.0, 0.0),
        boxddd::QueryFilter::default(),
    )
    .unwrap()
    .unwrap();

    assert_eq!(hit.entity, Some(near));
    assert_ne!(hit.entity, Some(far));
}

#[test]
fn ray_cast_returns_all_mapped_hits_along_ray() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let near = static_sphere(&mut app, Vec3::new(0.0, 0.0, 0.0), 0.35);
    let far = static_sphere(&mut app, Vec3::new(2.0, 0.0, 0.0), 0.35);

    run_fixed_frames(&mut app, 2);

    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    let hits = cast_ray(
        context,
        Vec3::new(-2.0, 0.0, 0.0),
        Vec3::new(5.0, 0.0, 0.0),
        boxddd::QueryFilter::default(),
    )
    .unwrap();
    let entities = hits.iter().map(|hit| hit.entity).collect::<Vec<_>>();

    assert!(entities.contains(&Some(near)), "hits: {hits:?}");
    assert!(entities.contains(&Some(far)), "hits: {hits:?}");
}

#[test]
fn ray_miss_returns_none() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    static_sphere(&mut app, Vec3::new(0.0, 0.0, 0.0), 0.35);

    run_fixed_frames(&mut app, 2);

    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    let hit = cast_ray_closest(
        context,
        Vec3::new(-2.0, 4.0, 0.0),
        Vec3::new(5.0, 0.0, 0.0),
        boxddd::QueryFilter::default(),
    )
    .unwrap();

    assert!(hit.is_none());
}

#[test]
fn query_filter_mask_excludes_shapes() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let included = app
        .world_mut()
        .spawn((
            RigidBody::Static,
            Collider::sphere(0.35),
            Transform::from_xyz(0.0, 0.0, 0.0),
            PhysicsMaterial {
                filter: boxddd::Filter {
                    category_bits: 0b10,
                    mask_bits: u64::MAX,
                    group_index: 0,
                },
                ..Default::default()
            },
        ))
        .id();

    run_fixed_frames(&mut app, 2);

    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    let hits = overlap_aabb(
        context,
        Vec3::new(-1.0, -1.0, -1.0),
        Vec3::new(1.0, 1.0, 1.0),
        boxddd::QueryFilter::default().mask_bits(0b10),
    )
    .unwrap();
    assert!(hits.iter().any(|hit| hit.entity == Some(included)));

    let excluded = overlap_aabb(
        context,
        Vec3::new(-1.0, -1.0, -1.0),
        Vec3::new(1.0, 1.0, 1.0),
        boxddd::QueryFilter::default().mask_bits(0b100),
    )
    .unwrap();
    assert!(excluded.is_empty());
}

#[test]
fn child_colliders_rotate_local_geometry_before_translation() {
    let rotation = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    for (collider, offset, point, direction) in [
        (
            Collider::Sphere {
                center: Vec3::X,
                radius: 0.25,
            },
            Vec3::ZERO,
            Vec3::new(0.0, 1.25, 0.0),
            Vec3::NEG_Y,
        ),
        (
            Collider::compound_sphere(Vec3::X, 0.25, boxddd::SurfaceMaterial::default()),
            Vec3::X * 4.0,
            Vec3::new(4.0, 1.25, 0.0),
            Vec3::NEG_Y,
        ),
        (
            Collider::mesh_box(
                Vec3::X,
                Vec3::new(0.5, 0.25, 0.25),
                Vec3::new(2.0, 1.0, 1.0),
                true,
            ),
            Vec3::X * 4.0,
            Vec3::new(4.1, 3.0, 0.0),
            Vec3::NEG_Y,
        ),
        (
            Collider::mesh_grid(4, 2, 1.0, 2, Vec3::ONE, true),
            Vec3::X * 4.0,
            Vec3::new(4.0, 1.25, 0.1),
            Vec3::X,
        ),
    ] {
        let mut app = physics_app(BoxdddPhysicsSettings::default());
        let parent = app.world_mut().spawn(RigidBody::Static).id();
        let child = app
            .world_mut()
            .spawn((
                ChildOf(parent),
                collider,
                Transform::from_translation(offset).with_rotation(rotation),
            ))
            .id();
        run_fixed_frames(&mut app, 2);
        let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
        let hit = cast_ray_closest(
            context,
            point - direction,
            direction * 2.0,
            boxddd::QueryFilter::default(),
        )
        .unwrap()
        .unwrap_or_else(|| panic!("missing hit for {collider:?}"));
        assert_eq!(hit.entity, Some(child));
        assert!(hit.point.abs_diff_eq(point, 1e-4), "{collider:?}: {hit:?}");
    }
}

#[test]
fn root_and_transformed_child_mesh_grids_expose_all_material_slots() -> boxddd::Result<()> {
    let mut app = physics_app(Default::default());
    let material = PhysicsMaterial {
        friction: 0.25,
        ..Default::default()
    };
    let root = app
        .world_mut()
        .spawn((
            RigidBody::Static,
            Collider::mesh_grid(4, 2, 1.0, 2, Vec3::ONE, true),
            material,
        ))
        .id();
    let child = app
        .world_mut()
        .spawn((
            ChildOf(root),
            Collider::mesh_grid(4, 2, 1.0, 3, Vec3::ONE, true),
            Transform::from_xyz(5.0, 0.0, 0.0).with_rotation(Quat::from_rotation_y(0.5)),
            material,
        ))
        .id();
    run_fixed_frames(&mut app, 2);

    let custom = boxddd::SurfaceMaterial {
        friction: 0.9,
        user_material_id: 42,
        ..Default::default()
    };
    for (entity, count) in [(root, 2), (child, 3)] {
        let shape = app.world().get::<BoxdddShape>(entity).unwrap().id();
        let mut context = app.world_mut().non_send_mut::<BoxdddPhysicsContext>();
        let world = context.world_mut().unwrap();
        assert_eq!(world.shape_mesh_material_count(shape)?, count);
        for index in 0..count {
            assert_eq!(
                world.shape_mesh_surface_material(shape, index)?.friction,
                material.friction
            );
        }
        world.set_shape_mesh_material(shape, 1, custom)?;
        assert_eq!(world.shape_mesh_surface_material(shape, 1)?, custom);
        assert_eq!(
            world.shape_mesh_surface_material(shape, 0)?.friction,
            material.friction
        );
    }
    Ok(())
}

#[test]
fn height_field_rejects_child_offsets_without_creating_misplaced_geometry() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let parent = app.world_mut().spawn(RigidBody::Static).id();
    let children = [
        Transform::from_xyz(1.0, 0.0, 0.0),
        Transform::from_rotation(Quat::from_rotation_x(0.5)),
    ]
    .map(|transform| {
        app.world_mut()
            .spawn((
                ChildOf(parent),
                Collider::height_field_grid(3, 3, Vec3::ONE, false),
                transform,
            ))
            .id()
    });
    run_fixed_frames(&mut app, 2);
    let errors = app
        .world_mut()
        .resource_mut::<Messages<BoxdddErrorMessage>>()
        .drain()
        .collect::<Vec<_>>();
    for child in children {
        assert!(app.world().get::<BoxdddShape>(child).is_none());
        assert!(errors.contains(&BoxdddErrorMessage {
            entity: Some(child),
            operation: BoxdddOperation::CreateShape,
            error: boxddd::Error::InvalidValue {
                context: "collider.height_field_grid.local_transform",
                reason: boxddd::error::InvalidValueReason::InvalidCombination,
            },
        }));
    }
}

#[test]
fn transformed_hull_enforces_the_native_minimum_scale() {
    let hull = |x| {
        Collider::transformed_hull(
            HullDescriptor::rock(1.0),
            Vec3::ZERO,
            Quat::IDENTITY,
            Vec3::new(x, 1.0, 1.0),
        )
    };
    assert_eq!(
        hull(0.001).validate(),
        Err(boxddd::Error::InvalidValue {
            context: "shape.scale",
            reason: boxddd::error::InvalidValueReason::OutOfRange,
        })
    );
    assert_eq!(hull(0.01).validate(), Ok(()));
}

#[test]
fn mesh_minimum_scale_is_enforced_consistently_for_root_and_child_colliders() {
    let sub_min = Vec3::new(0.001, 1.0, 1.0);
    for collider in [
        Collider::mesh_box(Vec3::ZERO, Vec3::new(100.0, 1.0, 1.0), sub_min, true),
        Collider::mesh_grid(2, 2, 100.0, 1, sub_min, true),
    ] {
        assert_eq!(
            collider.validate(),
            Err(boxddd::Error::InvalidValue {
                context: "shape.scale",
                reason: boxddd::error::InvalidValueReason::OutOfRange,
            })
        );
    }

    let valid_scale = Vec3::new(0.01, 1.0, 1.0);
    for collider in [
        Collider::mesh_box(Vec3::ZERO, Vec3::new(100.0, 1.0, 1.0), valid_scale, true),
        Collider::mesh_grid(2, 2, 100.0, 1, valid_scale, true),
    ] {
        let mut app = physics_app(Default::default());
        let body = app.world_mut().spawn(RigidBody::Static).id();
        let children = [0.0, 5.0].map(|x| {
            app.world_mut()
                .spawn((ChildOf(body), collider, Transform::from_xyz(x, 0.0, 0.0)))
                .id()
        });
        run_fixed_frames(&mut app, 2);
        let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
        for (child, x) in children.into_iter().zip([0.0, 5.0]) {
            // At the native 0.01 minimum each mesh extends one unit on X.
            let hit = cast_ray_closest(
                context,
                Vec3::new(x + 0.75, 3.0, 0.2),
                -Vec3::Y * 5.0,
                boxddd::QueryFilter::default(),
            )
            .unwrap()
            .unwrap();
            assert_eq!(hit.entity, Some(child));
        }
    }
}
