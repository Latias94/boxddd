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
fn failed_dynamic_transition_keeps_static_sync_and_retries_after_mesh_replacement() {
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

    app.world_mut()
        .entity_mut(entity)
        .insert((RigidBody::Dynamic, Transform::from_xyz(0.0, 5.0, 0.0)));
    app.update();
    let world = physics_world(&app);
    assert_eq!(world.body_type(body).unwrap(), boxddd::BodyType::Static);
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
    assert!(world.body_linear_velocity(body).unwrap().y < 0.0);
    let position = bevy_boxddd::to_bevy_pos(world.body_position(body).unwrap());
    assert!(position.y < 5.0);
    assert_eq!(
        app.world().get::<Transform>(entity).unwrap().translation,
        position
    );
}

#[test]
fn pending_type_changes_follow_new_requests_and_stop_on_despawn() {
    use bevy_ecs::message::Messages;

    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let [changed, removed] = std::array::from_fn(|_| {
        app.world_mut()
            .spawn((
                RigidBody::Static,
                Collider::mesh_box(Vec3::ZERO, Vec3::ONE, Vec3::ONE, true),
            ))
            .id()
    });
    run_fixed_frames(&mut app, 2);
    for entity in [changed, removed] {
        app.world_mut()
            .entity_mut(entity)
            .insert(RigidBody::Dynamic);
    }
    app.update();
    let mut errors = app
        .world_mut()
        .resource_mut::<Messages<BoxdddErrorMessage>>();
    assert_eq!(
        errors
            .drain()
            .filter(|msg| msg.operation == BoxdddOperation::ApplyBodyControl)
            .count(),
        2
    );

    app.world_mut().despawn(removed);
    app.world_mut()
        .entity_mut(changed)
        .insert((RigidBody::Kinematic, Collider::sphere(0.5)));
    app.update();
    let body = app.world().get::<BoxdddBody>(changed).unwrap().id();
    assert_eq!(
        physics_world(&app).body_type(body).unwrap(),
        boxddd::BodyType::Kinematic
    );
    assert!(
        app.world()
            .resource::<Messages<BoxdddErrorMessage>>()
            .is_empty()
    );
}
