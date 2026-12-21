use bevy_app::App;
use bevy_boxddd::prelude::*;
use bevy_ecs::entity::{EntityCloner, EntityHashMap};
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::message::Messages;
use bevy_math::Vec3;
use bevy_time::{Fixed, Time, TimePlugin, TimeUpdateStrategy};
use bevy_transform::components::Transform;
use static_assertions::{assert_impl_all, assert_not_impl_any};
use std::process::Command;

assert_impl_all!(Collider: Send, Sync);
assert_not_impl_any!(BoxdddPhysicsPlugin: Default);

const fn assert_static<T: 'static>() {}
const _: fn() = assert_static::<Collider>;

fn physics_app(settings: BoxdddPhysicsSettings) -> App {
    physics_app_with_foundation(boxddd::FoundationConfig::default(), settings)
}

fn physics_app_with_foundation(
    foundation_config: boxddd::FoundationConfig,
    settings: BoxdddPhysicsSettings,
) -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin)
        .insert_resource(TimeUpdateStrategy::FixedTimesteps(1))
        .add_plugins(BoxdddPhysicsPlugin::new(foundation_config).with_settings(settings));
    app
}

fn run_fixed_frames(app: &mut App, count: usize) {
    for _ in 0..count {
        app.update();
    }
}

fn physics_world(app: &App) -> &boxddd::World {
    app.world()
        .get_non_send::<BoxdddPhysicsContext>()
        .and_then(BoxdddPhysicsContext::world)
        .expect("physics world should be initialized")
}

#[test]
fn plugin_new_uses_default_per_app_settings() {
    let mut app = App::new();
    app.add_plugins(TimePlugin)
        .insert_resource(TimeUpdateStrategy::FixedTimesteps(1))
        .add_plugins(BoxdddPhysicsPlugin::new(boxddd::FoundationConfig::default()));

    let settings = app.world().resource::<BoxdddPhysicsSettings>();
    let expected = BoxdddPhysicsSettings::default();
    assert_eq!(settings.gravity, expected.gravity);
    assert_eq!(settings.sub_step_count, expected.sub_step_count);
    assert_eq!(
        settings.fixed_timestep_seconds,
        expected.fixed_timestep_seconds
    );
    assert_eq!(settings.error_policy, expected.error_policy);
}

#[test]
fn plugin_inserts_non_send_context_and_uses_settings() {
    let settings = BoxdddPhysicsSettings {
        gravity: Vec3::new(0.0, -3.0, 0.0),
        ..Default::default()
    };
    let app = physics_app(settings);

    let context = app
        .world()
        .get_non_send::<BoxdddPhysicsContext>()
        .expect("plugin should insert the non-send physics context");
    let gravity = context
        .world()
        .expect("world should be initialized")
        .gravity()
        .unwrap();

    assert_eq!(gravity, boxddd::Vec3::new(0.0, -3.0, 0.0));
}

#[test]
fn invalid_world_settings_emit_error_message() {
    let settings = BoxdddPhysicsSettings {
        gravity: Vec3::new(f32::NAN, 0.0, 0.0),
        ..Default::default()
    };
    let mut app = physics_app(settings);

    let messages = app
        .world_mut()
        .resource_mut::<Messages<BoxdddErrorMessage>>()
        .drain()
        .collect::<Vec<_>>();
    assert!(messages.iter().any(|message| {
        message.operation == BoxdddOperation::CreateWorld
            && message.error
                == boxddd::Error::InvalidValue {
                    context: "world.gravity",
                    reason: boxddd::error::InvalidValueReason::NonFinite,
                }
    }));

    let context = app
        .world()
        .get_non_send::<BoxdddPhysicsContext>()
        .expect("disabled context should still be inserted");
    assert!(context.world().is_none());
}

#[test]
fn invalid_fixed_timestep_settings_emit_error_message() {
    for seconds in [0.0, 1e-12, f64::MAX] {
        let settings = BoxdddPhysicsSettings {
            fixed_timestep_seconds: Some(seconds),
            ..Default::default()
        };
        let mut app = physics_app(settings);

        let messages = app
            .world_mut()
            .resource_mut::<Messages<BoxdddErrorMessage>>()
            .drain()
            .collect::<Vec<_>>();
        assert!(messages.iter().any(|message| {
            message.operation == BoxdddOperation::ConfigureFixedTimestep
                && message.error
                    == boxddd::Error::InvalidValue {
                        context: "physics.fixed_timestep_seconds",
                        reason: boxddd::error::InvalidValueReason::OutOfRange,
                    }
        }));

        let context = app
            .world()
            .get_non_send::<BoxdddPhysicsContext>()
            .expect("valid world context should still be inserted");
        assert!(context.world().is_some());
        assert_eq!(
            app.world().resource::<Time<Fixed>>().timestep(),
            Time::<Fixed>::default().timestep()
        );
    }
}

#[test]
fn nonfinite_fixed_timestep_emits_typed_error_message() {
    let settings = BoxdddPhysicsSettings {
        fixed_timestep_seconds: Some(f64::NAN),
        ..Default::default()
    };
    let mut app = physics_app(settings);

    let messages = app
        .world_mut()
        .resource_mut::<Messages<BoxdddErrorMessage>>()
        .drain()
        .collect::<Vec<_>>();
    assert!(messages.iter().any(|message| {
        message.operation == BoxdddOperation::ConfigureFixedTimestep
            && message.error
                == boxddd::Error::InvalidValue {
                    context: "physics.fixed_timestep_seconds",
                    reason: boxddd::error::InvalidValueReason::NonFinite,
                }
    }));
}

#[test]
fn bodies_and_simple_colliders_are_created_and_cleaned_up() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Dynamic,
            Collider::capsule_y(0.5, 0.2),
            Transform::from_xyz(0.0, 2.0, 0.0),
        ))
        .id();

    run_fixed_frames(&mut app, 2);

    let body = *app
        .world()
        .entity(entity)
        .get::<BoxdddBody>()
        .expect("plugin should insert BoxdddBody");
    let shape = *app
        .world()
        .entity(entity)
        .get::<BoxdddShape>()
        .expect("plugin should insert BoxdddShape");
    let world = physics_world(&app);
    assert_eq!(world.contains_body(body.id()), Ok(true));
    assert_eq!(world.contains_shape(shape.id()), Ok(true));

    app.world_mut().entity_mut(entity).despawn();
    run_fixed_frames(&mut app, 2);

    assert_eq!(physics_world(&app).contains_body(body.id()), Ok(false));
}

#[test]
fn unchanged_settings_apply_when_body_is_created_and_later_edits_update_it() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let entity = app
        .world_mut()
        .spawn((
            BodySettings {
                gravity_scale: 0.25,
                linear_damping: 0.2,
                angular_damping: 0.3,
                sleep_enabled: false,
                bullet: true,
            },
            Transform::from_xyz(0.0, 2.0, 0.0),
        ))
        .id();

    // Let Changed<BodySettings> expire before this entity becomes a body.
    run_fixed_frames(&mut app, 3);
    app.world_mut()
        .entity_mut(entity)
        .insert(RigidBody::Dynamic);
    app.update();

    let body_id = app.world().entity(entity).get::<BoxdddBody>().unwrap().id();
    {
        let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
        let world = context.world().unwrap();
        assert_eq!(world.body_gravity_scale(body_id).unwrap(), 0.25);
        assert_eq!(world.body_linear_damping(body_id).unwrap(), 0.2);
        assert_eq!(world.body_angular_damping(body_id).unwrap(), 0.3);
        assert!(!world.body_sleep_enabled(body_id).unwrap());
        assert!(world.body_bullet(body_id).unwrap());
    }

    app.world_mut().entity_mut(entity).insert(BodySettings {
        gravity_scale: 1.5,
        linear_damping: 0.4,
        angular_damping: 0.6,
        sleep_enabled: true,
        bullet: false,
    });
    run_fixed_frames(&mut app, 2);

    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    let world = context.world().unwrap();
    assert_eq!(world.body_gravity_scale(body_id).unwrap(), 1.5);
    assert_eq!(world.body_linear_damping(body_id).unwrap(), 0.4);
    assert_eq!(world.body_angular_damping(body_id).unwrap(), 0.6);
    assert!(world.body_sleep_enabled(body_id).unwrap());
    assert!(!world.body_bullet(body_id).unwrap());
}

#[test]
fn invalid_body_settings_emit_error_without_creating_body() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Dynamic,
            BodySettings {
                gravity_scale: f32::NAN,
                ..Default::default()
            },
            Transform::from_xyz(0.0, 2.0, 0.0),
        ))
        .id();

    run_fixed_frames(&mut app, 2);

    assert!(app.world().entity(entity).get::<BoxdddBody>().is_none());

    let messages = app
        .world_mut()
        .resource_mut::<Messages<BoxdddErrorMessage>>()
        .drain()
        .collect::<Vec<_>>();
    assert!(messages.iter().any(|message| {
        message.operation == BoxdddOperation::CreateBody
            && message.entity == Some(entity)
            && message.error
                == boxddd::Error::InvalidValue {
                    context: "body_settings.gravity_scale",
                    reason: boxddd::error::InvalidValueReason::NonFinite,
                }
    }));
}

#[test]
fn removing_body_component_recreates_body_and_shape_without_stale_ids() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Dynamic,
            Collider::sphere(0.5),
            Transform::from_xyz(0.0, 2.0, 0.0),
        ))
        .id();

    run_fixed_frames(&mut app, 2);

    let old_body = *app.world().entity(entity).get::<BoxdddBody>().unwrap();
    let old_shape = *app.world().entity(entity).get::<BoxdddShape>().unwrap();

    app.world_mut().entity_mut(entity).remove::<BoxdddBody>();
    run_fixed_frames(&mut app, 2);

    let new_body = *app
        .world()
        .entity(entity)
        .get::<BoxdddBody>()
        .expect("body should be recreated when the authoring component remains");
    let new_shape = *app
        .world()
        .entity(entity)
        .get::<BoxdddShape>()
        .expect("shape should be recreated against the replacement body");

    let world = physics_world(&app);
    assert_eq!(world.contains_body(old_body.id()), Ok(false));
    assert_eq!(world.contains_shape(old_shape.id()), Ok(false));
    assert_eq!(world.contains_body(new_body.id()), Ok(true));
    assert_eq!(world.contains_shape(new_shape.id()), Ok(true));
}

#[test]
fn removing_collider_component_destroys_shape_but_keeps_body() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Dynamic,
            Collider::sphere(0.5),
            Transform::from_xyz(0.0, 2.0, 0.0),
        ))
        .id();

    run_fixed_frames(&mut app, 2);

    let body = *app.world().entity(entity).get::<BoxdddBody>().unwrap();
    let shape = *app.world().entity(entity).get::<BoxdddShape>().unwrap();

    app.world_mut().entity_mut(entity).remove::<Collider>();
    run_fixed_frames(&mut app, 2);

    let world = physics_world(&app);
    assert_eq!(world.contains_body(body.id()), Ok(true));
    assert_eq!(world.contains_shape(shape.id()), Ok(false));
    assert!(app.world().entity(entity).get::<BoxdddBody>().is_some());
    assert!(app.world().entity(entity).get::<BoxdddShape>().is_none());
}

#[test]
fn invalid_collider_dimensions_emit_error_message() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Dynamic,
            Collider::sphere(-1.0),
            Transform::from_xyz(0.0, 2.0, 0.0),
        ))
        .id();

    run_fixed_frames(&mut app, 2);

    assert!(app.world().entity(entity).get::<BoxdddBody>().is_some());
    assert!(app.world().entity(entity).get::<BoxdddShape>().is_none());

    let messages = app
        .world_mut()
        .resource_mut::<Messages<BoxdddErrorMessage>>()
        .drain()
        .collect::<Vec<_>>();
    assert!(messages.iter().any(|message| {
        message.operation == BoxdddOperation::CreateShape
            && message.entity == Some(entity)
            && message.error
                == boxddd::Error::InvalidValue {
                    context: "collider.sphere.radius",
                    reason: boxddd::error::InvalidValueReason::OutOfRange,
                }
    }));
}

#[test]
fn orphan_collider_emits_error_without_creating_shape() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let entity = app.world_mut().spawn(Collider::sphere(0.5)).id();

    run_fixed_frames(&mut app, 2);

    assert!(app.world().entity(entity).get::<BoxdddShape>().is_none());

    let messages = app
        .world_mut()
        .resource_mut::<Messages<BoxdddErrorMessage>>()
        .drain()
        .collect::<Vec<_>>();
    assert!(messages.iter().any(|message| {
        message.operation == BoxdddOperation::CreateShape
            && message.entity == Some(entity)
            && message.error
                == boxddd::Error::InvalidValue {
                    context: "collider.parent",
                    reason: boxddd::error::InvalidValueReason::InvalidCombination,
                }
    }));
}

#[test]
fn child_colliders_create_multiple_shapes_for_one_body() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let body = app
        .world_mut()
        .spawn((RigidBody::Dynamic, Transform::from_xyz(0.0, 2.0, 0.0)))
        .id();
    let left = app
        .world_mut()
        .spawn((Collider::sphere(0.25), ChildOf(body)))
        .id();
    let right = app
        .world_mut()
        .spawn((Collider::sphere(0.35), ChildOf(body)))
        .id();

    run_fixed_frames(&mut app, 2);

    let body_id = app.world().entity(body).get::<BoxdddBody>().unwrap().id();
    let left_shape = app.world().entity(left).get::<BoxdddShape>().unwrap().id();
    let right_shape = app.world().entity(right).get::<BoxdddShape>().unwrap().id();
    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();

    assert_ne!(left_shape, right_shape);
    assert_eq!(context.shape_entity(left_shape), Some(left));
    assert_eq!(context.shape_entity(right_shape), Some(right));
    assert_eq!(
        context.world().unwrap().shape_body(left_shape).unwrap(),
        body_id
    );
    assert_eq!(
        context.world().unwrap().shape_body(right_shape).unwrap(),
        body_id
    );
}

#[test]
fn child_collider_transform_offsets_shape_geometry() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let body = app
        .world_mut()
        .spawn((RigidBody::Static, Transform::from_xyz(0.0, 0.0, 0.0)))
        .id();
    let collider = app
        .world_mut()
        .spawn((
            Collider::sphere(0.25),
            Transform::from_xyz(1.0, 0.0, 0.0),
            ChildOf(body),
        ))
        .id();

    run_fixed_frames(&mut app, 2);

    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    let hit = bevy_boxddd::cast_ray_closest(
        context,
        Vec3::new(1.0, -1.0, 0.0),
        Vec3::new(0.0, 2.0, 0.0),
        boxddd::QueryFilter::default(),
    )
    .unwrap()
    .unwrap();

    assert_eq!(hit.entity, Some(collider));
    assert!((hit.point.x - 1.0).abs() < 0.01, "hit: {hit:?}");
}

#[test]
fn removing_one_child_collider_only_destroys_that_shape() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let body = app
        .world_mut()
        .spawn((RigidBody::Dynamic, Transform::from_xyz(0.0, 2.0, 0.0)))
        .id();
    let left = app
        .world_mut()
        .spawn((Collider::sphere(0.25), ChildOf(body)))
        .id();
    let right = app
        .world_mut()
        .spawn((Collider::sphere(0.35), ChildOf(body)))
        .id();

    run_fixed_frames(&mut app, 2);

    let left_shape = app.world().entity(left).get::<BoxdddShape>().unwrap().id();
    let right_shape = app.world().entity(right).get::<BoxdddShape>().unwrap().id();

    app.world_mut().entity_mut(left).despawn();
    run_fixed_frames(&mut app, 2);

    let world = physics_world(&app);
    assert_eq!(world.contains_shape(left_shape), Ok(false));
    assert_eq!(world.contains_shape(right_shape), Ok(true));
    assert!(app.world().entity(right).get::<BoxdddShape>().is_some());
}

#[test]
fn despawning_body_destroys_child_collider_shapes() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let body = app
        .world_mut()
        .spawn((RigidBody::Dynamic, Transform::from_xyz(0.0, 2.0, 0.0)))
        .id();
    let left = app
        .world_mut()
        .spawn((Collider::sphere(0.25), ChildOf(body)))
        .id();
    let right = app
        .world_mut()
        .spawn((Collider::sphere(0.35), ChildOf(body)))
        .id();

    run_fixed_frames(&mut app, 2);

    let body_id = app.world().entity(body).get::<BoxdddBody>().unwrap().id();
    let left_shape = app.world().entity(left).get::<BoxdddShape>().unwrap().id();
    let right_shape = app.world().entity(right).get::<BoxdddShape>().unwrap().id();

    app.world_mut().entity_mut(body).despawn();
    run_fixed_frames(&mut app, 2);

    let world = physics_world(&app);
    assert_eq!(world.contains_body(body_id), Ok(false));
    assert_eq!(world.contains_shape(left_shape), Ok(false));
    assert_eq!(world.contains_shape(right_shape), Ok(false));
}

#[test]
fn readding_child_collider_component_replaces_shape_id() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let body = app
        .world_mut()
        .spawn((RigidBody::Dynamic, Transform::from_xyz(0.0, 2.0, 0.0)))
        .id();
    let collider = app
        .world_mut()
        .spawn((Collider::sphere(0.25), ChildOf(body)))
        .id();

    run_fixed_frames(&mut app, 2);

    let old_shape = app
        .world()
        .entity(collider)
        .get::<BoxdddShape>()
        .unwrap()
        .id();

    app.world_mut().entity_mut(collider).remove::<Collider>();
    run_fixed_frames(&mut app, 2);
    assert_eq!(physics_world(&app).contains_shape(old_shape), Ok(false));
    assert!(app.world().entity(collider).get::<BoxdddShape>().is_none());

    app.world_mut()
        .entity_mut(collider)
        .insert(Collider::sphere(0.35));
    run_fixed_frames(&mut app, 2);

    let new_shape = app
        .world()
        .entity(collider)
        .get::<BoxdddShape>()
        .unwrap()
        .id();
    assert_eq!(physics_world(&app).contains_shape(new_shape), Ok(true));
    assert_ne!(old_shape, new_shape);
}

#[test]
fn changing_collider_descriptor_recreates_native_shape() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Dynamic,
            Collider::sphere(0.25),
            Transform::from_xyz(0.0, 1.0, 0.0),
        ))
        .id();

    run_fixed_frames(&mut app, 2);
    let old_shape = app
        .world()
        .entity(entity)
        .get::<BoxdddShape>()
        .unwrap()
        .id();

    app.world_mut()
        .entity_mut(entity)
        .insert(Collider::capsule_y(0.35, 0.12));
    run_fixed_frames(&mut app, 3);

    let new_shape = app
        .world()
        .entity(entity)
        .get::<BoxdddShape>()
        .unwrap()
        .id();
    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    let world = context.world().unwrap();

    assert_eq!(world.contains_shape(old_shape), Ok(false));
    assert_eq!(world.contains_shape(new_shape), Ok(true));
    assert_ne!(old_shape, new_shape);
    assert_eq!(
        world.shape_type(new_shape).unwrap(),
        boxddd::ShapeType::Capsule
    );
}

#[test]
fn changing_physics_material_recreates_native_shape() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Dynamic,
            Collider::sphere(0.25),
            PhysicsMaterial {
                filter: boxddd::Filter {
                    category_bits: 0b10,
                    mask_bits: u64::MAX,
                    group_index: 0,
                },
                ..Default::default()
            },
            Transform::from_xyz(0.0, 1.0, 0.0),
        ))
        .id();

    run_fixed_frames(&mut app, 2);
    let old_shape = app
        .world()
        .entity(entity)
        .get::<BoxdddShape>()
        .unwrap()
        .id();

    app.world_mut().entity_mut(entity).insert(PhysicsMaterial {
        is_sensor: true,
        enable_sensor_events: true,
        filter: boxddd::Filter {
            category_bits: 0b100,
            mask_bits: 0b1000,
            group_index: 0,
        },
        ..Default::default()
    });
    run_fixed_frames(&mut app, 3);

    let new_shape = app
        .world()
        .entity(entity)
        .get::<BoxdddShape>()
        .unwrap()
        .id();
    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    let world = context.world().unwrap();
    let filter = world.shape_filter(new_shape).unwrap();

    assert_eq!(world.contains_shape(old_shape), Ok(false));
    assert_eq!(world.contains_shape(new_shape), Ok(true));
    assert_ne!(old_shape, new_shape);
    assert!(world.shape_sensor(new_shape).unwrap());
    assert_eq!(filter.category_bits, 0b100);
    assert_eq!(filter.mask_bits, 0b1000);
}

#[test]
fn reparenting_child_collider_recreates_shape_on_new_body() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let first_body = app
        .world_mut()
        .spawn((RigidBody::Dynamic, Transform::from_xyz(0.0, 2.0, 0.0)))
        .id();
    let second_body = app
        .world_mut()
        .spawn((RigidBody::Dynamic, Transform::from_xyz(2.0, 2.0, 0.0)))
        .id();
    let collider = app
        .world_mut()
        .spawn((Collider::sphere(0.25), ChildOf(first_body)))
        .id();

    run_fixed_frames(&mut app, 2);

    let old_shape = app
        .world()
        .entity(collider)
        .get::<BoxdddShape>()
        .unwrap()
        .id();

    app.world_mut()
        .entity_mut(collider)
        .insert(ChildOf(second_body));
    run_fixed_frames(&mut app, 2);

    let new_shape = app
        .world()
        .entity(collider)
        .get::<BoxdddShape>()
        .unwrap()
        .id();
    let second_body_id = app
        .world()
        .entity(second_body)
        .get::<BoxdddBody>()
        .unwrap()
        .id();
    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    let world = context.world().unwrap();

    assert_eq!(world.contains_shape(old_shape), Ok(false));
    assert_eq!(world.contains_shape(new_shape), Ok(true));
    assert_eq!(world.shape_body(new_shape).unwrap(), second_body_id);
}

#[test]
fn advanced_static_colliders_create_shapes() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let descriptors = [
        Collider::mesh_box(Vec3::ZERO, Vec3::splat(1.0), Vec3::ONE, true),
        Collider::mesh_grid(3, 3, 1.0, 1, Vec3::ONE, true),
        Collider::height_field_grid(3, 3, Vec3::ONE, false),
        Collider::compound_sphere(Vec3::ZERO, 0.5, boxddd::SurfaceMaterial::default()),
        Collider::created_rock_hull(0.5),
        Collider::transformed_rock_hull(0.5, Vec3::ZERO, bevy_math::Quat::IDENTITY, Vec3::ONE),
    ];

    for (index, collider) in descriptors.into_iter().enumerate() {
        app.world_mut().spawn((
            RigidBody::Static,
            collider,
            Transform::from_xyz(index as f32 * 2.0, 0.0, 0.0),
        ));
    }

    run_fixed_frames(&mut app, 2);

    let mut query = app.world_mut().query::<(&Collider, Option<&BoxdddShape>)>();
    let created = query
        .iter(app.world())
        .filter(|(_, shape)| shape.is_some())
        .count();

    assert_eq!(created, descriptors.len());
}

#[test]
fn advanced_colliders_on_dynamic_bodies_emit_errors() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let static_only_descriptors = [
        Collider::mesh_box(Vec3::ZERO, Vec3::splat(1.0), Vec3::ONE, true),
        Collider::mesh_grid(3, 3, 1.0, 1, Vec3::ONE, true),
        Collider::height_field_grid(3, 3, Vec3::ONE, false),
        Collider::compound_sphere(Vec3::ZERO, 0.5, boxddd::SurfaceMaterial::default()),
    ];
    let dynamic_hull_descriptors = [
        Collider::created_rock_hull(0.5),
        Collider::transformed_rock_hull(0.5, Vec3::ZERO, bevy_math::Quat::IDENTITY, Vec3::ONE),
    ];

    for (index, collider) in static_only_descriptors
        .into_iter()
        .chain(dynamic_hull_descriptors)
        .enumerate()
    {
        app.world_mut().spawn((
            RigidBody::Dynamic,
            collider,
            Transform::from_xyz(index as f32 * 2.0, 2.0, 0.0),
        ));
    }

    run_fixed_frames(&mut app, 2);

    let mut query = app.world_mut().query::<(&Collider, Option<&BoxdddShape>)>();
    let created = query
        .iter(app.world())
        .filter(|(_, shape)| shape.is_some())
        .count();
    assert_eq!(created, dynamic_hull_descriptors.len());

    let messages = app
        .world_mut()
        .resource_mut::<Messages<BoxdddErrorMessage>>()
        .drain()
        .collect::<Vec<_>>();
    let create_shape_errors = messages
        .iter()
        .filter(|message| {
            message.operation == BoxdddOperation::CreateShape
                && message.error
                    == boxddd::Error::InvalidValue {
                        context: "collider.body_type",
                        reason: boxddd::error::InvalidValueReason::InvalidCombination,
                    }
        })
        .count();

    assert_eq!(create_shape_errors, static_only_descriptors.len());
}

const FOUNDATION_SUBPROCESS_ENV: &str = "BOXDDD_BEVY_FOUNDATION_CASE";

#[test]
fn plugin_foundation_lifecycle_subprocess() {
    let Some(case) = std::env::var_os(FOUNDATION_SUBPROCESS_ENV) else {
        for case in ["same-config", "conflict"] {
            let status = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "plugin_lifecycle::plugin_foundation_lifecycle_subprocess",
                    "--nocapture",
                ])
                .env(FOUNDATION_SUBPROCESS_ENV, case)
                .status()
                .unwrap();
            assert!(status.success(), "Foundation subprocess case {case} failed");
        }
        return;
    };

    match case.to_string_lossy().as_ref() {
        "same-config" => {
            let config = boxddd::FoundationConfig {
                length_units_per_meter: 2.0,
            };
            let first = physics_app_with_foundation(config, BoxdddPhysicsSettings::default());
            let second = physics_app_with_foundation(config, BoxdddPhysicsSettings::default());
            let first_context = first
                .world()
                .get_non_send::<BoxdddPhysicsContext>()
                .unwrap();
            let second_context = second
                .world()
                .get_non_send::<BoxdddPhysicsContext>()
                .unwrap();
            let first_foundation = first_context.foundation().unwrap();
            assert!(std::ptr::eq(
                first_foundation,
                second_context.foundation().unwrap()
            ));
            assert_eq!(first_foundation.config(), config);
            assert_eq!(
                first_context
                    .world()
                    .unwrap()
                    .restitution_threshold()
                    .unwrap(),
                2.0
            );
            assert_eq!(first_foundation.activity().ordinary_owners, 2);
            drop(second);
            assert_eq!(first_foundation.activity().ordinary_owners, 1);
            drop(first);
            assert_eq!(first_foundation.activity().ordinary_owners, 0);
        }
        "conflict" => {
            let custom = boxddd::FoundationConfig {
                length_units_per_meter: 2.0,
            };
            let first = physics_app_with_foundation(custom, BoxdddPhysicsSettings::default());
            let first_context = first
                .world()
                .get_non_send::<BoxdddPhysicsContext>()
                .unwrap();
            let foundation = first_context.foundation().unwrap();
            assert_eq!(foundation.config(), custom);

            let mut conflicting = physics_app_with_foundation(
                boxddd::FoundationConfig::default(),
                BoxdddPhysicsSettings::default(),
            );
            assert!(
                conflicting
                    .world()
                    .get_non_send::<BoxdddPhysicsContext>()
                    .unwrap()
                    .world()
                    .is_none()
            );
            let errors = conflicting
                .world_mut()
                .resource_mut::<Messages<BoxdddErrorMessage>>()
                .drain()
                .collect::<Vec<_>>();
            assert!(errors.iter().any(|message| {
                message.operation == BoxdddOperation::InitializeFoundation
                    && message.error == boxddd::Error::FoundationConflict
            }));
            assert_eq!(foundation.activity().ordinary_owners, 1);

            drop(first);
            let mut after_drop = physics_app_with_foundation(
                boxddd::FoundationConfig::default(),
                BoxdddPhysicsSettings::default(),
            );
            let errors = after_drop
                .world_mut()
                .resource_mut::<Messages<BoxdddErrorMessage>>()
                .drain()
                .collect::<Vec<_>>();
            assert!(errors.iter().any(|message| {
                message.operation == BoxdddOperation::InitializeFoundation
                    && message.error == boxddd::Error::FoundationConflict
            }));
        }
        other => panic!("unknown Foundation subprocess case: {other}"),
    }
}

#[test]
fn changing_rigid_body_type_preserves_native_handles_and_removal_retires_them() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let entity = app
        .world_mut()
        .spawn((RigidBody::Static, Collider::cube(0.5), Transform::IDENTITY))
        .id();
    run_fixed_frames(&mut app, 2);
    let body = app.world().get::<BoxdddBody>(entity).unwrap().id();
    let shape = app.world().get::<BoxdddShape>(entity).unwrap().id();
    assert_eq!(
        physics_world(&app).body(body).unwrap().kind().unwrap(),
        boxddd::BodyType::Static
    );
    for kind in [RigidBody::Dynamic, RigidBody::Kinematic] {
        *app.world_mut().get_mut::<RigidBody>(entity).unwrap() = kind;
        app.update();
        assert_eq!(
            physics_world(&app).body(body).unwrap().kind().unwrap(),
            kind.into()
        );
        assert_eq!(app.world().get::<BoxdddBody>(entity).unwrap().id(), body);
        assert_eq!(app.world().get::<BoxdddShape>(entity).unwrap().id(), shape);
    }
    app.world_mut().entity_mut(entity).remove::<RigidBody>();
    app.update();
    assert!(app.world().get::<BoxdddBody>(entity).is_none());
    assert!(app.world().get::<BoxdddShape>(entity).is_none());
    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    assert_eq!(context.body_entity(body), None);
    assert_eq!(context.shape_entity(shape), None);
    assert!(!physics_world(&app).contains_body(body).unwrap());
    assert!(!physics_world(&app).contains_shape(shape).unwrap());
}

#[test]
fn batch_despawn_retires_attached_shapes_and_shared_joints_only_once() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let survivor = app
        .world_mut()
        .spawn((RigidBody::Static, Collider::cube(0.25)))
        .id();
    let mut previous = survivor;
    let mut entities = Vec::new();
    for i in 1..=16 {
        let body = app
            .world_mut()
            .spawn((
                RigidBody::Dynamic,
                Collider::sphere(0.2),
                Transform::from_xyz(i as f32, 0.0, 0.0),
            ))
            .id();
        let child = app
            .world_mut()
            .spawn((
                ChildOf(body),
                Collider::sphere(0.1),
                Transform::from_xyz(0.0, 0.5, 0.0),
            ))
            .id();
        let joint = app
            .world_mut()
            .spawn((JointTarget::new(previous, body), Joint::distance(1.0)))
            .id();
        entities.push((body, child, joint));
        previous = body;
    }
    run_fixed_frames(&mut app, 2);
    let mut removed = Vec::new();
    for (body, child, joint) in entities {
        let ecs = app.world();
        removed.push((
            ecs.get::<BoxdddBody>(body).unwrap().id(),
            [body, child].map(|e| ecs.get::<BoxdddShape>(e).unwrap().id()),
            joint,
            ecs.get::<BoxdddJoint>(joint).unwrap().id(),
        ));
        app.world_mut().entity_mut(body).despawn();
    }
    app.update();
    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    let world = physics_world(&app);
    for (body, shapes, entity, joint) in removed {
        assert!(context.body_entity(body).is_none());
        assert!(!world.contains_body(body).unwrap());
        for shape in shapes {
            assert!(context.shape_entity(shape).is_none());
            assert!(!world.contains_shape(shape).unwrap());
        }
        assert!(app.world().get::<BoxdddJoint>(entity).is_none());
        assert!(context.joint_entity(joint).is_none());
        assert!(!world.contains_joint(joint).unwrap());
    }
    let body = app.world().get::<BoxdddBody>(survivor).unwrap().id();
    let shape = app.world().get::<BoxdddShape>(survivor).unwrap().id();
    assert_eq!(context.body_entity(body), Some(survivor));
    assert_eq!(context.shape_entity(shape), Some(survivor));
    assert!(world.body(body).unwrap().joints().unwrap().is_empty());
    assert!(
        !app.world_mut()
            .resource_mut::<Messages<BoxdddErrorMessage>>()
            .drain()
            .any(|error| matches!(
                error.operation,
                BoxdddOperation::DestroyBody
                    | BoxdddOperation::DestroyShape
                    | BoxdddOperation::DestroyJoint
            ))
    );
}

#[test]
fn replacing_a_static_only_collider_and_changing_type_in_one_tick() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Static,
            Collider::mesh_box(Vec3::ZERO, Vec3::ONE, Vec3::ONE, true),
        ))
        .id();
    run_fixed_frames(&mut app, 2);
    let id = app.world().get::<BoxdddBody>(entity).unwrap().id();
    let old_shape = app.world().get::<BoxdddShape>(entity).unwrap().id();
    app.world_mut()
        .entity_mut(entity)
        .insert((RigidBody::Dynamic, Collider::sphere(0.3)));
    app.update();
    let world = physics_world(&app);
    assert!(!world.contains_shape(old_shape).unwrap());
    assert_eq!(
        world.body(id).unwrap().kind().unwrap(),
        boxddd::BodyType::Dynamic
    );
    let replacement = app.world().get::<BoxdddShape>(entity).unwrap().id();
    assert_eq!(world.shape_body(replacement).unwrap(), id);
}

#[test]
fn cloning_entities_creates_independent_native_handles() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let anchor = app.world_mut().spawn(RigidBody::Static).id();
    let body = app
        .world_mut()
        .spawn((RigidBody::Dynamic, Collider::sphere(0.25)))
        .id();
    let joint = app
        .world_mut()
        .spawn((JointTarget::new(anchor, body), Joint::distance(1.0)))
        .id();
    run_fixed_frames(&mut app, 2);
    let mut mapper = EntityHashMap::default();
    for source in [anchor, body, joint] {
        mapper.insert(source, app.world_mut().spawn_empty().id());
    }
    let mut cloner = EntityCloner::default();
    let [anchor_copy, copy, link] = [anchor, body, joint]
        .map(|source| cloner.clone_entity_mapped(app.world_mut(), source, &mut mapper));
    app.update();
    let ecs = app.world();
    let original_body = ecs.get::<BoxdddBody>(body).unwrap().id();
    let original_shape = ecs.get::<BoxdddShape>(body).unwrap().id();
    let original_joint = ecs.get::<BoxdddJoint>(joint).unwrap().id();
    assert_ne!(original_body, ecs.get::<BoxdddBody>(copy).unwrap().id());
    assert_ne!(original_shape, ecs.get::<BoxdddShape>(copy).unwrap().id());
    let cloned_joint = ecs.get::<BoxdddJoint>(link).unwrap().id();
    assert_ne!(original_joint, cloned_joint);
    assert_eq!(
        *ecs.get::<JointTarget>(link).unwrap(),
        JointTarget::new(anchor_copy, copy)
    );
    let world = physics_world(&app);
    assert_eq!(
        world.joint_body_a(cloned_joint).unwrap(),
        ecs.get::<BoxdddBody>(anchor_copy).unwrap().id()
    );
    assert_eq!(
        world.joint_body_b(cloned_joint).unwrap(),
        ecs.get::<BoxdddBody>(copy).unwrap().id()
    );
    app.world_mut().entity_mut(link).despawn();
    app.world_mut().entity_mut(copy).despawn();
    app.update();
    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    assert_eq!(context.body_entity(original_body), Some(body));
    assert_eq!(context.shape_entity(original_shape), Some(body));
    assert_eq!(context.joint_entity(original_joint), Some(joint));
}

#[test]
fn observer_can_change_type_during_body_creation() {
    use bevy_ecs::prelude::{Add, On, Query};
    let mut app = physics_app(Default::default());
    app.add_observer(
        |event: On<Add<BoxdddBody>>, mut bodies: Query<&mut RigidBody>| {
            *bodies.get_mut(event.entity).unwrap() = RigidBody::Kinematic;
        },
    );
    let entity = app.world_mut().spawn(RigidBody::Static).id();
    run_fixed_frames(&mut app, 2);
    let id = app.world().get::<BoxdddBody>(entity).unwrap().id();
    assert_eq!(
        physics_world(&app).body_type(id),
        Ok(boxddd::BodyType::Kinematic)
    );
}

#[test]
fn removing_body_settings_restores_defaults_without_recreating_the_body() {
    let mut app = physics_app(Default::default());
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Dynamic,
            BodySettings {
                gravity_scale: 0.2,
                linear_damping: 0.3,
                angular_damping: 0.4,
                sleep_enabled: false,
                bullet: true,
            },
        ))
        .id();
    run_fixed_frames(&mut app, 2);
    let id = app.world().get::<BoxdddBody>(entity).unwrap().id();
    app.world_mut().entity_mut(entity).remove::<BodySettings>();
    app.update();
    let world = physics_world(&app);
    let defaults = BodySettings::default();
    assert_eq!(world.body_gravity_scale(id), Ok(defaults.gravity_scale));
    assert_eq!(world.body_linear_damping(id), Ok(defaults.linear_damping));
    assert_eq!(world.body_angular_damping(id), Ok(defaults.angular_damping));
    assert_eq!(world.body_sleep_enabled(id), Ok(defaults.sleep_enabled));
    assert_eq!(world.body_bullet(id), Ok(defaults.bullet));
}

#[test]
fn descriptors_reject_over_budget_grids_and_nonpositive_distances() {
    for size in [4000, 10_000, i32::MAX] {
        assert!(
            Collider::mesh_grid(size, size, 1.0, 1, Vec3::ONE, false)
                .validate()
                .is_err()
        );
    }
    for size in [21_000, 32_769, i32::MAX] {
        assert!(
            Collider::height_field_grid(size, size, Vec3::ONE, false)
                .validate()
                .is_err()
        );
    }
    for length in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(Joint::distance(length).validate().is_err());
    }
    assert!(Joint::distance(0.1).validate().is_ok());
}
