use super::{physics_app, physics_world, run_fixed_frames};
use bevy_boxddd::prelude::*;
use bevy_math::Vec3;
use bevy_transform::components::Transform;

#[test]
fn fixed_step_moves_dynamic_body_and_syncs_transform() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());

    app.world_mut().spawn((
        RigidBody::Static,
        Collider::cuboid(10.0, 0.5, 10.0),
        Transform::from_xyz(0.0, -0.5, 0.0),
    ));
    let falling = app
        .world_mut()
        .spawn((
            RigidBody::Dynamic,
            Collider::sphere(0.5),
            Transform::from_xyz(0.0, 4.0, 0.0),
        ))
        .id();

    for _ in 0..8 {
        app.update();
    }

    let transform = app
        .world()
        .entity(falling)
        .get::<Transform>()
        .expect("falling body should still have a Transform");
    assert!(transform.translation.y < 4.0);
}

#[test]
fn static_body_uses_bevy_authored_transform() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let ground = app
        .world_mut()
        .spawn((
            RigidBody::Static,
            Collider::cuboid(10.0, 0.5, 10.0),
            Transform::from_xyz(0.0, -1.25, 0.0),
        ))
        .id();

    for _ in 0..4 {
        app.update();
    }

    let body = app.world().entity(ground).get::<BoxdddBody>().unwrap().id();
    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    let position = context.world().unwrap().body_position(body).unwrap();

    assert_eq!(position, boxddd::Pos::new(0.0, -1.25, 0.0));
}

#[test]
fn kinematic_to_static_reapplies_the_unchanged_authored_pose() {
    let mut app = physics_app(Default::default());
    let pose = Transform::from_xyz(3.0, 1.0, 0.0);
    let entity = app
        .world_mut()
        .spawn((RigidBody::Kinematic, pose, LinearVelocity(Vec3::X)))
        .id();
    run_fixed_frames(&mut app, 5);
    let id = app.world().get::<BoxdddBody>(entity).unwrap().id();
    assert!(physics_world(&app).body_position(id).unwrap().x > 3.0);
    assert_eq!(app.world().get::<Transform>(entity), Some(&pose));

    app.world_mut().entity_mut(entity).insert(RigidBody::Static);
    app.update();
    let world = physics_world(&app);
    assert_eq!(world.body_type(id).unwrap(), boxddd::BodyType::Static);
    assert_eq!(
        world.body_position(id).unwrap(),
        boxddd::Pos::new(3.0, 1.0, 0.0)
    );
}

#[test]
fn linear_velocity_component_controls_body_before_sync() {
    let settings = BoxdddPhysicsSettings {
        gravity: Vec3::ZERO,
        ..Default::default()
    };
    let mut app = physics_app(settings);
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Dynamic,
            Collider::sphere(0.5),
            LinearVelocity(Vec3::new(2.0, 0.0, 0.0)),
            Transform::from_xyz(0.0, 1.0, 0.0),
        ))
        .id();

    for _ in 0..4 {
        app.update();
    }

    let transform = app.world().entity(entity).get::<Transform>().unwrap();
    assert!(transform.translation.x > 0.0);
}

#[test]
fn external_impulse_is_applied_once_and_then_removed() {
    let settings = BoxdddPhysicsSettings {
        gravity: Vec3::ZERO,
        ..Default::default()
    };
    let mut app = physics_app(settings);
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Dynamic,
            Collider::sphere(0.5),
            ExternalImpulse::at_center(Vec3::new(6.0, 0.0, 0.0)),
            Transform::from_xyz(0.0, 1.0, 0.0),
        ))
        .id();

    for _ in 0..4 {
        app.update();
    }

    let transform = app.world().entity(entity).get::<Transform>().unwrap();
    assert!(transform.translation.x > 0.0);
    assert!(
        app.world()
            .entity(entity)
            .get::<ExternalImpulse>()
            .is_none()
    );
}

#[test]
fn fixed_update_sets_expose_reconciled_handles_events_and_transforms_in_order() {
    use bevy_app::FixedUpdate;
    use bevy_ecs::prelude::*;

    fn launch(mut commands: Commands, new: Query<Entity, (Added<BoxdddBody>, With<BoxdddShape>)>) {
        commands
            .entity(new.single().unwrap())
            .insert(LinearVelocity(Vec3::X));
    }

    fn before_writeback(
        mut moves: MessageReader<BoxdddBodyMoveMessage>,
        transforms: Query<&Transform>,
    ) {
        let movement = moves.read().next().unwrap();
        assert!(movement.transform.p.x > 0.0);
        assert_eq!(
            transforms
                .get(movement.entity.unwrap())
                .unwrap()
                .translation,
            Vec3::ZERO
        );
    }

    fn after_writeback(transforms: Query<&Transform>, frame: Res<BoxdddDebugDrawFrame>) {
        assert!(transforms.single().unwrap().translation.x > 0.0);
        assert!(frame.commands().is_empty());
    }

    let mut app = physics_app(BoxdddPhysicsSettings::default());
    app.world_mut()
        .resource_mut::<BoxdddDebugDrawSettings>()
        .enabled = true;
    app.add_systems(
        FixedUpdate,
        (
            launch
                .after(BoxdddPhysicsSet::Reconcile)
                .before(BoxdddPhysicsSet::Inputs),
            before_writeback
                .after(BoxdddPhysicsSet::Events)
                .before(BoxdddPhysicsSet::Transforms),
            after_writeback
                .after(BoxdddPhysicsSet::Transforms)
                .before(BoxdddPhysicsSet::DebugDraw),
        ),
    );
    app.world_mut().spawn((
        RigidBody::Dynamic,
        Collider::cube(0.25),
        Transform::IDENTITY,
    ));
    run_fixed_frames(&mut app, 2);
    assert!(
        !app.world()
            .resource::<BoxdddDebugDrawFrame>()
            .commands()
            .is_empty()
    );
}

#[test]
fn failed_dynamic_transition_keeps_static_sync_and_applies_impulse_once_after_mesh_replacement() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Static,
            Collider::mesh_box(Vec3::ZERO, Vec3::ONE, Vec3::ONE, true),
            Transform::IDENTITY,
        ))
        .id();
    run_fixed_frames(&mut app, 2);
    let body = app.world().get::<BoxdddBody>(entity).unwrap().id();

    let impulse = ExternalImpulse::at_center(Vec3::X);
    app.world_mut().entity_mut(entity).insert((
        RigidBody::Dynamic,
        Transform::from_xyz(0.0, 5.0, 0.0),
        impulse,
    ));
    app.update();
    let world = physics_world(&app);
    assert_eq!(world.body_type(body).unwrap(), boxddd::BodyType::Static);
    assert_eq!(app.world().get::<ExternalImpulse>(entity), Some(&impulse));
    assert_eq!(world.body_position(body).unwrap().y, 5.0);
    assert_eq!(
        app.world().get::<Transform>(entity).unwrap().translation.y,
        5.0
    );

    app.world_mut()
        .entity_mut(entity)
        .insert(Collider::sphere(0.5));
    app.update();
    let world = physics_world(&app);
    assert_eq!(world.body_type(body).unwrap(), boxddd::BodyType::Dynamic);
    assert!(app.world().get::<ExternalImpulse>(entity).is_none());
    let velocity = world.body_linear_velocity(body).unwrap();
    assert!(velocity.x > 0.0 && velocity.y < 0.0);
    assert!((velocity.x - world.body_inverse_mass(body).unwrap()).abs() < 1e-5);
    let position = bevy_boxddd::to_bevy_pos(world.body_position(body).unwrap());
    assert!(position.y < 5.0);
    assert_eq!(
        app.world().get::<Transform>(entity).unwrap().translation,
        position
    );

    app.update();
    let next = physics_world(&app).body_linear_velocity(body).unwrap();
    assert!((next.x - velocity.x).abs() < 1e-5);
}

#[test]
fn mesh_grid_material_rebuild_preserves_pending_dynamic_transition() {
    let mut app = physics_app(Default::default());
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Static,
            Collider::mesh_grid(4, 2, 1.0, 2, Vec3::ONE, true),
            PhysicsMaterial::default(),
        ))
        .id();
    check_mesh_grid_material_rebuild(&mut app, entity, entity, 0.2);
}

#[test]
fn child_mesh_grid_material_rebuild_preserves_pending_dynamic_transition() {
    use bevy_ecs::hierarchy::ChildOf;

    let mut app = physics_app(Default::default());
    let parent = app.world_mut().spawn(RigidBody::Static).id();
    let child = app
        .world_mut()
        .spawn((
            ChildOf(parent),
            Collider::mesh_grid(4, 2, 1.0, 2, Vec3::ONE, true),
            PhysicsMaterial::default(),
        ))
        .id();
    check_mesh_grid_material_rebuild(&mut app, parent, child, 0.3);
}

fn check_mesh_grid_material_rebuild(
    app: &mut bevy_app::App,
    owner: bevy_ecs::entity::Entity,
    collider: bevy_ecs::entity::Entity,
    friction: f32,
) {
    use bevy_ecs::message::Messages;

    run_fixed_frames(app, 2);
    let body = app.world().get::<BoxdddBody>(owner).unwrap().id();
    let original = app.world().get::<BoxdddShape>(collider).unwrap().id();
    let impulse = ExternalImpulse::at_center(Vec3::X);
    app.world_mut()
        .entity_mut(owner)
        .insert((RigidBody::Dynamic, impulse));

    let assert_pending = |app: &mut bevy_app::App| {
        assert_eq!(
            physics_world(app).body_type(body),
            Ok(boxddd::BodyType::Static)
        );
        assert_eq!(app.world().get::<ExternalImpulse>(owner), Some(&impulse));
        let mut errors = app
            .world_mut()
            .resource_mut::<Messages<BoxdddErrorMessage>>();
        assert_eq!(
            errors.drain().collect::<Vec<_>>(),
            [BoxdddErrorMessage {
                operation: BoxdddOperation::ApplyBodyControl,
                entity: Some(owner),
                error: boxddd::Error::InvalidValue {
                    context: "body.type",
                    reason: boxddd::error::InvalidValueReason::InvalidCombination,
                },
            }]
        );
    };
    app.update();
    assert_pending(app);

    app.world_mut()
        .get_mut::<PhysicsMaterial>(collider)
        .unwrap()
        .friction = friction;
    app.update();
    assert_pending(app);
    let rebuilt = app.world().get::<BoxdddShape>(collider).unwrap().id();
    let world = physics_world(app);
    assert_ne!(rebuilt, original);
    assert_eq!(world.shape_body(rebuilt), Ok(body));
    assert_eq!(world.shape_type(rebuilt), Ok(boxddd::ShapeType::Mesh));
    assert_eq!(world.shape_friction(rebuilt), Ok(friction));

    app.world_mut()
        .entity_mut(collider)
        .insert(Collider::sphere(0.5));
    app.update();
    let world = physics_world(app);
    assert_eq!(world.body_type(body), Ok(boxddd::BodyType::Dynamic));
    assert!(app.world().get::<ExternalImpulse>(owner).is_none());
    let vx = world.body_linear_velocity(body).unwrap().x;
    assert!(vx > 0.0);
    assert!((vx - world.body_inverse_mass(body).unwrap()).abs() < 1e-5);
    app.update();
    assert!((physics_world(app).body_linear_velocity(body).unwrap().x - vx).abs() < 1e-5);
}

#[test]
fn disabled_mesh_blocks_parent_transition_until_it_has_its_own_body() {
    use bevy_ecs::entity_disabling::Disabled;
    use bevy_ecs::hierarchy::ChildOf;

    let mut app = physics_app(Default::default());
    let parent = app.world_mut().spawn(RigidBody::Static).id();
    let child = app
        .world_mut()
        .spawn((
            ChildOf(parent),
            Collider::mesh_box(Vec3::ZERO, Vec3::ONE, Vec3::ONE, true),
        ))
        .id();
    run_fixed_frames(&mut app, 2);
    let body = app.world().get::<BoxdddBody>(parent).unwrap().id();
    let mesh = app.world().get::<BoxdddShape>(child).unwrap().id();

    // Cleanup retires the old mesh, but the disabled child still declares it.
    app.world_mut().entity_mut(child).insert((
        Disabled,
        PhysicsMaterial {
            friction: 0.2,
            ..Default::default()
        },
    ));
    app.world_mut()
        .entity_mut(parent)
        .insert(RigidBody::Kinematic);
    app.update();
    let world = physics_world(&app);
    assert_eq!(world.contains_shape(mesh), Ok(false));
    assert_eq!(world.body_type(body), Ok(boxddd::BodyType::Static));

    app.world_mut()
        .entity_mut(child)
        .remove::<Disabled>()
        .insert(RigidBody::Static);
    app.update();
    let world = physics_world(&app);
    assert_eq!(world.body_type(body), Ok(boxddd::BodyType::Kinematic));
    let child_body = app.world().get::<BoxdddBody>(child).unwrap().id();
    let mesh = app.world().get::<BoxdddShape>(child).unwrap().id();
    assert_eq!(world.shape_body(mesh), Ok(child_body));
}

#[test]
fn pending_type_changes_follow_new_requests_and_stop_on_despawn() {
    use bevy_ecs::message::Messages;

    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let [changed, cancelled, removed] = std::array::from_fn(|_| {
        app.world_mut()
            .spawn((
                RigidBody::Static,
                Collider::mesh_box(Vec3::ZERO, Vec3::ONE, Vec3::ONE, true),
            ))
            .id()
    });
    run_fixed_frames(&mut app, 2);
    let removed_body = app.world().get::<BoxdddBody>(removed).unwrap().id();
    let impulse = ExternalImpulse::at_center(Vec3::X);
    for entity in [changed, cancelled, removed] {
        app.world_mut()
            .entity_mut(entity)
            .insert((RigidBody::Dynamic, impulse));
    }
    // A premature force submission would emit an extra validation error.
    app.world_mut()
        .entity_mut(removed)
        .insert(ExternalForce::at_center(Vec3::NAN));
    app.update();
    for entity in [changed, cancelled, removed] {
        assert_eq!(app.world().get::<ExternalImpulse>(entity), Some(&impulse));
    }
    let mut errors = app
        .world_mut()
        .resource_mut::<Messages<BoxdddErrorMessage>>();
    assert_eq!(
        errors
            .drain()
            .filter(|msg| msg.operation == BoxdddOperation::ApplyBodyControl)
            .count(),
        3
    );

    app.world_mut().despawn(removed);
    app.world_mut()
        .entity_mut(cancelled)
        .insert(RigidBody::Static);
    app.world_mut()
        .entity_mut(changed)
        .insert((RigidBody::Kinematic, Collider::sphere(0.5)));
    app.update();
    let body = app.world().get::<BoxdddBody>(changed).unwrap().id();
    assert_eq!(
        physics_world(&app).body_type(body).unwrap(),
        boxddd::BodyType::Kinematic
    );
    let body = app.world().get::<BoxdddBody>(cancelled).unwrap().id();
    assert_eq!(
        physics_world(&app).body_type(body).unwrap(),
        boxddd::BodyType::Static
    );
    assert!(app.world().get::<ExternalImpulse>(cancelled).is_none());
    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    assert_eq!(context.body_entity(removed_body), None);
    assert!(
        app.world()
            .resource::<Messages<BoxdddErrorMessage>>()
            .is_empty()
    );
}

#[test]
fn parented_body_without_local_transform_follows_parent() {
    check_parented_body_without_local_transform(None, boxddd::Pos::new(5.0, 6.0, 7.0));
}

#[test]
fn parented_body_without_local_transform_stays_put_when_sync_is_disabled() {
    check_parented_body_without_local_transform(
        Some(TransformSyncMode::None),
        boxddd::Pos::new(1.0, 2.0, 3.0),
    );
}

#[test]
fn parented_body_without_local_transform_ignores_parent_in_physics_to_bevy_mode() {
    check_parented_body_without_local_transform(
        Some(TransformSyncMode::PhysicsToBevy),
        boxddd::Pos::new(1.0, 2.0, 3.0),
    );
}

fn check_parented_body_without_local_transform(
    mode: Option<TransformSyncMode>,
    expected: boxddd::Pos,
) {
    use bevy_ecs::hierarchy::ChildOf;

    let mut app = physics_app(Default::default());
    let parent = app
        .world_mut()
        .spawn(Transform::from_xyz(1.0, 2.0, 3.0))
        .id();
    let child = app
        .world_mut()
        .spawn((ChildOf(parent), RigidBody::Static, Collider::sphere(0.5)))
        .id();
    if let Some(mode) = mode {
        app.world_mut().entity_mut(child).insert(mode);
    }
    run_fixed_frames(&mut app, 2);
    let id = app.world().get::<BoxdddBody>(child).unwrap().id();
    assert!(app.world().get::<Transform>(child).is_none());
    assert_eq!(
        physics_world(&app).body_position(id),
        Ok(boxddd::Pos::new(1.0, 2.0, 3.0))
    );

    app.world_mut()
        .entity_mut(parent)
        .insert(Transform::from_xyz(5.0, 6.0, 7.0));
    app.update();
    assert_eq!(physics_world(&app).body_position(id), Ok(expected));
    assert!(app.world().get::<Transform>(child).is_none());
}

#[test]
fn parented_body_follows_ancestor_edits_without_transform_propagation() {
    use bevy_ecs::hierarchy::ChildOf;
    use bevy_math::Quat;
    let mut app = physics_app(Default::default());
    let mut root_pose = Transform::from_xyz(4.0, 5.0, 6.0)
        .with_rotation(Quat::from_rotation_y(1.1))
        .with_scale(Vec3::splat(2.0));
    let parent_pose = Transform::from_xyz(1.0, 0.0, 0.0).with_rotation(Quat::from_rotation_z(0.6));
    let local = Transform::from_xyz(0.0, 2.0, 1.0).with_rotation(Quat::from_rotation_x(0.25));
    let root = app.world_mut().spawn(root_pose).id();
    let parent = app.world_mut().spawn((ChildOf(root), parent_pose)).id();
    let child = app
        .world_mut()
        .spawn((ChildOf(parent), RigidBody::Static, local))
        .id();
    run_fixed_frames(&mut app, 2);
    let id = app.world().get::<BoxdddBody>(child).unwrap().id();
    for _ in 0..2 {
        let pose = bevy_boxddd::to_bevy_transform(physics_world(&app).body_transform(id).unwrap());
        let expected = root_pose * parent_pose * local;
        assert!(pose.translation.abs_diff_eq(expected.translation, 1e-5));
        assert!(pose.rotation.abs_diff_eq(expected.rotation, 1e-5));
        assert_eq!(app.world().get::<Transform>(child), Some(&local));
        root_pose.translation += Vec3::X;
        root_pose.rotate_z(0.25);
        app.world_mut().entity_mut(root).insert(root_pose);
        app.update();
    }
}

#[test]
fn simulated_child_writes_local_pose_relative_to_current_simulated_parent() {
    use bevy_ecs::hierarchy::ChildOf;
    use bevy_math::Quat;
    let mut app = physics_app(BoxdddPhysicsSettings {
        gravity: Vec3::ZERO,
        ..Default::default()
    });
    let parent_pose = Transform::from_xyz(-2.0, 4.0, 1.0)
        .with_scale(Vec3::splat(2.0))
        .with_rotation(Quat::from_rotation_z(1.1));
    let local = Transform::from_xyz(1.0, 0.0, 0.0)
        .with_rotation(Quat::from_rotation_x(0.25))
        .with_scale(Vec3::new(1.0, 2.0, 3.0));
    let parent = app
        .world_mut()
        .spawn((parent_pose, RigidBody::Dynamic, LinearVelocity(Vec3::X)))
        .id();
    let child = app
        .world_mut()
        .spawn((ChildOf(parent), RigidBody::Dynamic, local))
        .id();
    run_fixed_frames(&mut app, 3);
    let id = app.world().get::<BoxdddBody>(child).unwrap().id();
    let pose = bevy_boxddd::to_bevy_transform(physics_world(&app).body_transform(id).unwrap());
    let expected = parent_pose * local;
    assert!(pose.translation.abs_diff_eq(expected.translation, 1e-5));
    assert!(pose.rotation.abs_diff_eq(expected.rotation, 1e-5));
    let parent_now = *app.world().get::<Transform>(parent).unwrap();
    let child_now = *app.world().get::<Transform>(child).unwrap();
    assert!(parent_now.translation.x > parent_pose.translation.x);
    assert_ne!(child_now.translation, local.translation);
    assert_eq!(child_now.scale, local.scale);
    let actual = parent_now * child_now;
    assert!(actual.translation.abs_diff_eq(pose.translation, 1e-5));
    assert!(actual.rotation.abs_diff_eq(pose.rotation, 1e-5));
}

#[test]
fn invalid_parent_scale_is_rejected_and_recoverable() {
    use bevy_ecs::{hierarchy::ChildOf, message::Messages};
    let mut app = physics_app(Default::default());
    let parent = app.world_mut().spawn_empty().id();
    let body = app
        .world_mut()
        .spawn((ChildOf(parent), RigidBody::Static, Transform::IDENTITY))
        .id();
    app.update();
    for scale in [
        Vec3::ZERO,
        Vec3::NEG_ONE,
        Vec3::new(1.0, 2.0, 1.0),
        Vec3::NAN,
        Vec3::INFINITY,
    ] {
        app.world_mut()
            .entity_mut(parent)
            .insert(Transform::from_scale(scale));
        app.update();
        assert!(app.world().get::<BoxdddBody>(body).is_none());
        let message = app
            .world_mut()
            .resource_mut::<Messages<BoxdddErrorMessage>>()
            .drain()
            .next()
            .unwrap();
        assert_eq!(message.entity, Some(body));
        assert!(matches!(
            message.error,
            boxddd::Error::InvalidValue {
                reason: boxddd::error::InvalidValueReason::InvalidCombination,
                ..
            }
        ));
    }
    app.world_mut()
        .entity_mut(parent)
        .insert(Transform::IDENTITY);
    app.update();
    assert!(app.world().get::<BoxdddBody>(body).is_some());
}

#[test]
fn stationary_writeback_and_unchanged_kinematic_input_are_suppressed() {
    use bevy_ecs::prelude::DetectChanges;
    let mut app = physics_app(BoxdddPhysicsSettings {
        gravity: Vec3::ZERO,
        ..Default::default()
    });
    let still = app
        .world_mut()
        .spawn((RigidBody::Dynamic, Transform::IDENTITY))
        .id();
    let moving = app
        .world_mut()
        .spawn((
            RigidBody::Kinematic,
            Transform::IDENTITY,
            LinearVelocity(Vec3::X),
        ))
        .id();
    run_fixed_frames(&mut app, 2);
    let changed = app
        .world()
        .entity(still)
        .get_ref::<Transform>()
        .unwrap()
        .last_changed();
    let id = app.world().get::<BoxdddBody>(moving).unwrap().id();
    let position = physics_world(&app).body_position(id).unwrap();
    app.update();
    assert_eq!(
        changed,
        app.world()
            .entity(still)
            .get_ref::<Transform>()
            .unwrap()
            .last_changed()
    );
    assert!(physics_world(&app).body_position(id).unwrap().x > position.x);
}

fn move_static_body_during_rejected_steps(
    app: &mut bevy_app::App,
    entity: bevy_ecs::entity::Entity,
) -> boxddd::BodyId {
    let body = app.world().get::<BoxdddBody>(entity).unwrap().id();
    app.world_mut()
        .get_mut::<Transform>(entity)
        .unwrap()
        .translation
        .x = 5.0;
    for _ in 0..4 {
        app.update();
        assert_eq!(physics_world(app).body_position(body).unwrap().x, 0.0);
    }
    body
}

#[test]
fn rejected_steps_do_not_accumulate_force_or_consume_impulses() {
    let mut app = physics_app(BoxdddPhysicsSettings {
        gravity: Vec3::ZERO,
        ..Default::default()
    });
    let ground = app
        .world_mut()
        .spawn((RigidBody::Static, Transform::IDENTITY))
        .id();
    run_fixed_frames(&mut app, 2);
    app.world_mut()
        .resource_mut::<BoxdddPhysicsSettings>()
        .sub_step_count = 1025;
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Dynamic,
            Collider::cube(0.5),
            ExternalForce::at_center(Vec3::X * 60.0),
            ExternalImpulse::at_center(Vec3::Y),
        ))
        .id();
    let ground_id = move_static_body_during_rejected_steps(&mut app, ground);
    let id = app.world().get::<BoxdddBody>(entity).unwrap().id();
    assert!(app.world().get::<ExternalImpulse>(entity).is_some());
    assert_eq!(
        physics_world(&app).body_linear_velocity(id).unwrap(),
        boxddd::Vec3::ZERO
    );
    app.world_mut()
        .resource_mut::<BoxdddPhysicsSettings>()
        .sub_step_count = 4;
    app.update();
    assert_eq!(physics_world(&app).body_position(ground_id).unwrap().x, 5.0);
    assert!(app.world().get::<ExternalImpulse>(entity).is_none());
    let velocity = bevy_boxddd::to_bevy_vec3(physics_world(&app).body_linear_velocity(id).unwrap());
    assert!(
        velocity.abs_diff_eq(Vec3::X + Vec3::Y, 1e-4),
        "{velocity:?}"
    );
    app.world_mut()
        .entity_mut(entity)
        .insert(ExternalImpulse::at_center(Vec3::NAN));
    app.update();
    assert!(app.world().get::<ExternalImpulse>(entity).is_some());
}

#[test]
fn dirty_mass_step_rejection_does_not_accumulate_force_or_consume_impulses() {
    let mut app = physics_app(BoxdddPhysicsSettings {
        gravity: Vec3::ZERO,
        ..Default::default()
    });
    let ground = app
        .world_mut()
        .spawn((RigidBody::Static, Transform::IDENTITY))
        .id();
    let entity = app
        .world_mut()
        .spawn((RigidBody::Dynamic, Collider::cube(0.5)))
        .id();
    run_fixed_frames(&mut app, 2);
    let id = app.world().get::<BoxdddBody>(entity).unwrap().id();

    // Attach an extra shape through world_mut() with deferred mass update so
    // World::check_step_ready rejects the next step before Inputs runs.
    let mut shape_def = boxddd::Foundation::get().unwrap().shape_def();
    shape_def.update_body_mass = false;
    shape_def.density = 1.0;
    app.world_mut()
        .non_send_mut::<BoxdddPhysicsContext>()
        .world_mut()
        .unwrap()
        .create_sphere_shape(
            id,
            &shape_def,
            &boxddd::Sphere::new(boxddd::Vec3::ZERO, 0.25),
        )
        .unwrap();

    app.world_mut().entity_mut(entity).insert((
        ExternalForce::at_center(Vec3::X * 60.0),
        ExternalImpulse::at_center(Vec3::Y),
    ));

    let ground_id = move_static_body_during_rejected_steps(&mut app, ground);
    assert!(
        app.world().get::<ExternalImpulse>(entity).is_some(),
        "ExternalImpulse must stay pending when World::check_step_ready rejects the tick"
    );
    assert_eq!(
        physics_world(&app).body_linear_velocity(id).unwrap(),
        boxddd::Vec3::ZERO,
        "ExternalForce must not accumulate across dirty-mass rejected ticks"
    );

    // Recompute mass and verify the pending impulse + single tick of force apply cleanly.
    app.world_mut()
        .non_send_mut::<BoxdddPhysicsContext>()
        .world_mut()
        .unwrap()
        .apply_mass_from_shapes(id)
        .unwrap();
    run_fixed_frames(&mut app, 1);
    assert_eq!(physics_world(&app).body_position(ground_id).unwrap().x, 5.0);
    assert!(app.world().get::<ExternalImpulse>(entity).is_none());
    let velocity = bevy_boxddd::to_bevy_vec3(physics_world(&app).body_linear_velocity(id).unwrap());
    assert!(velocity.x > 0.0 && velocity.y > 0.0, "{velocity:?}");
}

#[test]
fn overflowing_impulse_is_rejected_without_poisoning_velocity() {
    let mut app = physics_app(BoxdddPhysicsSettings {
        gravity: Vec3::ZERO,
        ..Default::default()
    });
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Dynamic,
            Collider::sphere(0.5),
            PhysicsMaterial {
                density: 1.0,
                ..Default::default()
            },
        ))
        .id();
    run_fixed_frames(&mut app, 2);
    let id = app.world().get::<BoxdddBody>(entity).unwrap().id();

    app.world_mut()
        .entity_mut(entity)
        .insert(ExternalImpulse::at_center(Vec3::new(f32::MAX, 0.0, 0.0)));
    run_fixed_frames(&mut app, 2);
    assert!(app.world().get::<ExternalImpulse>(entity).is_some());
    assert_eq!(
        physics_world(&app).body_linear_velocity(id).unwrap(),
        boxddd::Vec3::ZERO
    );
}
