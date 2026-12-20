use super::physics_app;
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
    super::run_fixed_frames(&mut app, 2);
    assert!(
        !app.world()
            .resource::<BoxdddDebugDrawFrame>()
            .commands()
            .is_empty()
    );
}
