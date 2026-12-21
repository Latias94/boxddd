use super::{physics_app, physics_world, run_fixed_frames};
use bevy_app::App;
use bevy_boxddd::prelude::*;
use bevy_ecs::message::Messages;
use bevy_math::Vec3;
use bevy_transform::components::Transform;

fn dynamic_body(app: &mut App, position: Vec3) -> bevy_ecs::entity::Entity {
    app.world_mut()
        .spawn((RigidBody::Dynamic, Transform::from_translation(position)))
        .id()
}

#[test]
fn every_public_joint_variant_creates_expected_native_joint_type() {
    let cases = [
        (Joint::distance(1.0), boxddd::JointType::Distance),
        (Joint::revolute(), boxddd::JointType::Revolute),
        (Joint::spherical(), boxddd::JointType::Spherical),
        (Joint::weld(), boxddd::JointType::Weld),
        (Joint::prismatic(), boxddd::JointType::Prismatic),
        (Joint::wheel(), boxddd::JointType::Wheel),
        (Joint::Filter, boxddd::JointType::Filter),
        (Joint::Motor, boxddd::JointType::Motor),
        (Joint::Mover, boxddd::JointType::Mover),
        (Joint::Parallel, boxddd::JointType::Parallel),
        (Joint::Pogo, boxddd::JointType::Pogo),
        (Joint::Tire, boxddd::JointType::Tire),
        (
            Joint::motion_lock(false, true, false, true),
            boxddd::JointType::MotionLock,
        ),
    ];

    for (joint, expected_type) in cases {
        let mut app = physics_app(BoxdddPhysicsSettings::default());
        let body_a = dynamic_body(&mut app, Vec3::new(-0.5, 0.0, 0.0));
        let body_b = dynamic_body(&mut app, Vec3::new(0.5, 0.0, 0.0));
        let joint_entity = app
            .world_mut()
            .spawn((JointTarget::new(body_a, body_b), joint))
            .id();

        run_fixed_frames(&mut app, 2);

        let joint_id = app
            .world()
            .entity(joint_entity)
            .get::<BoxdddJoint>()
            .unwrap()
            .id();
        let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
        let world = context.world().unwrap();

        assert!(
            world.contains_joint(joint_id).unwrap(),
            "{joint:?} should create a native joint"
        );
        assert_eq!(world.joint_type(joint_id).unwrap(), expected_type);
    }
}

#[test]
fn distance_joint_between_dynamic_bodies_creates_native_joint() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let body_a = dynamic_body(&mut app, Vec3::new(-0.5, 0.0, 0.0));
    let body_b = dynamic_body(&mut app, Vec3::new(0.5, 0.0, 0.0));
    let joint_entity = app
        .world_mut()
        .spawn((JointTarget::new(body_a, body_b), Joint::distance(1.0)))
        .id();

    run_fixed_frames(&mut app, 2);

    let joint_id = app
        .world()
        .entity(joint_entity)
        .get::<BoxdddJoint>()
        .unwrap()
        .id();
    let body_a_id = app.world().entity(body_a).get::<BoxdddBody>().unwrap().id();
    let body_b_id = app.world().entity(body_b).get::<BoxdddBody>().unwrap().id();
    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    let world = context.world().unwrap();

    assert_eq!(world.contains_joint(joint_id), Ok(true));
    assert_eq!(context.joint_entity(joint_id), Some(joint_entity));
    assert_eq!(
        world.joint_type(joint_id).unwrap(),
        boxddd::JointType::Distance
    );
    assert_eq!(world.joint_body_a(joint_id).unwrap(), body_a_id);
    assert_eq!(world.joint_body_b(joint_id).unwrap(), body_b_id);
}

#[test]
fn removing_joint_component_destroys_native_joint() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let body_a = dynamic_body(&mut app, Vec3::new(-0.5, 0.0, 0.0));
    let body_b = dynamic_body(&mut app, Vec3::new(0.5, 0.0, 0.0));
    let joint_entity = app
        .world_mut()
        .spawn((JointTarget::new(body_a, body_b), Joint::distance(1.0)))
        .id();

    run_fixed_frames(&mut app, 2);
    let joint_id = app
        .world()
        .entity(joint_entity)
        .get::<BoxdddJoint>()
        .unwrap()
        .id();

    app.world_mut().entity_mut(joint_entity).remove::<Joint>();
    run_fixed_frames(&mut app, 2);

    assert_eq!(physics_world(&app).contains_joint(joint_id), Ok(false));
    assert!(
        app.world()
            .entity(joint_entity)
            .get::<BoxdddJoint>()
            .is_none()
    );
}

#[test]
fn despawning_body_destroys_attached_joint_before_body_teardown() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let body_a = dynamic_body(&mut app, Vec3::new(-0.5, 0.0, 0.0));
    let body_b = dynamic_body(&mut app, Vec3::new(0.5, 0.0, 0.0));
    let joint_entity = app
        .world_mut()
        .spawn((JointTarget::new(body_a, body_b), Joint::distance(1.0)))
        .id();

    run_fixed_frames(&mut app, 2);
    let joint_id = app
        .world()
        .entity(joint_entity)
        .get::<BoxdddJoint>()
        .unwrap()
        .id();
    let body_a_id = app.world().entity(body_a).get::<BoxdddBody>().unwrap().id();

    app.world_mut().entity_mut(body_a).despawn();
    run_fixed_frames(&mut app, 2);

    let world = physics_world(&app);
    assert_eq!(world.contains_joint(joint_id), Ok(false));
    assert_eq!(world.contains_body(body_a_id), Ok(false));
    assert!(
        app.world()
            .entity(joint_entity)
            .get::<BoxdddJoint>()
            .is_none()
    );
}

#[test]
fn invalid_joint_endpoint_emits_error_without_joint_id() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let body_a = dynamic_body(&mut app, Vec3::new(-0.5, 0.0, 0.0));
    let missing_body = app.world_mut().spawn_empty().id();
    let joint_entity = app
        .world_mut()
        .spawn((JointTarget::new(body_a, missing_body), Joint::distance(1.0)))
        .id();

    run_fixed_frames(&mut app, 2);

    assert!(
        app.world()
            .entity(joint_entity)
            .get::<BoxdddJoint>()
            .is_none()
    );

    let messages = app
        .world_mut()
        .resource_mut::<Messages<BoxdddErrorMessage>>()
        .drain()
        .collect::<Vec<_>>();

    assert!(messages.iter().any(|message| {
        message.operation == BoxdddOperation::CreateJoint
            && message.entity == Some(joint_entity)
            && message.error
                == boxddd::Error::InvalidValue {
                    context: "joint.target.body_b",
                    reason: boxddd::error::InvalidValueReason::InvalidCombination,
                }
    }));
}

#[test]
fn changing_joint_target_recreates_native_joint() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let body_a = dynamic_body(&mut app, Vec3::new(-0.5, 0.0, 0.0));
    let body_b = dynamic_body(&mut app, Vec3::new(0.5, 0.0, 0.0));
    let body_c = dynamic_body(&mut app, Vec3::new(1.5, 0.0, 0.0));
    let joint_entity = app
        .world_mut()
        .spawn((JointTarget::new(body_a, body_b), Joint::distance(1.0)))
        .id();

    run_fixed_frames(&mut app, 2);
    let old_joint = app
        .world()
        .entity(joint_entity)
        .get::<BoxdddJoint>()
        .unwrap()
        .id();
    let body_c_id = app.world().entity(body_c).get::<BoxdddBody>().unwrap().id();

    app.world_mut()
        .entity_mut(joint_entity)
        .insert(JointTarget::new(body_a, body_c));
    run_fixed_frames(&mut app, 3);

    let new_joint = app
        .world()
        .entity(joint_entity)
        .get::<BoxdddJoint>()
        .unwrap()
        .id();
    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    let world = context.world().unwrap();

    assert_eq!(world.contains_joint(old_joint), Ok(false));
    assert_eq!(world.contains_joint(new_joint), Ok(true));
    assert_ne!(old_joint, new_joint);
    assert_eq!(world.joint_body_b(new_joint).unwrap(), body_c_id);
}

#[test]
fn changing_joint_descriptor_recreates_native_joint() {
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let body_a = dynamic_body(&mut app, Vec3::new(-0.5, 0.0, 0.0));
    let body_b = dynamic_body(&mut app, Vec3::new(0.5, 0.0, 0.0));
    let joint_entity = app
        .world_mut()
        .spawn((JointTarget::new(body_a, body_b), Joint::distance(1.0)))
        .id();

    run_fixed_frames(&mut app, 2);
    let old_joint = app
        .world()
        .entity(joint_entity)
        .get::<BoxdddJoint>()
        .unwrap()
        .id();

    app.world_mut()
        .entity_mut(joint_entity)
        .insert(Joint::distance(2.0));
    run_fixed_frames(&mut app, 3);

    let new_joint = app
        .world()
        .entity(joint_entity)
        .get::<BoxdddJoint>()
        .unwrap()
        .id();
    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    let world = context.world().unwrap();

    assert_eq!(world.contains_joint(old_joint), Ok(false));
    assert_eq!(world.contains_joint(new_joint), Ok(true));
    assert_ne!(old_joint, new_joint);
    assert_eq!(world.distance_joint_length(new_joint).unwrap(), 2.0);
}

#[test]
fn motion_lock_projects_each_axis_and_rebuilds_on_change() {
    use boxddd::Axis;
    let mut app = physics_app(BoxdddPhysicsSettings::default());
    let anchor = app.world_mut().spawn(RigidBody::Static).id();
    let body = dynamic_body(&mut app, Vec3::ZERO);
    let joint = app.world_mut().spawn(JointTarget::new(anchor, body)).id();
    app.update();
    for [x, y, z, angular] in [[true, false, true, true], [false, true, false, false]] {
        app.world_mut()
            .entity_mut(joint)
            .insert(Joint::motion_lock(x, y, z, angular));
        app.update();
        let id = app.world().get::<BoxdddJoint>(joint).unwrap().id();
        let world = physics_world(&app);
        for (axis, expected) in [(Axis::X, x), (Axis::Y, y), (Axis::Z, z)] {
            assert_eq!(
                world
                    .motion_lock_joint_linear_lock_enabled(id, axis)
                    .unwrap(),
                expected
            );
        }
        assert_eq!(
            world.motion_lock_joint_angular_lock_enabled(id).unwrap(),
            angular
        );
    }
}
