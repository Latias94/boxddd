use boxddd::error::{HandleKind, InvalidValueReason};
use boxddd::{
    BodyId, BodyType, DistanceJointDef, Error, FilterJointDef, JointId, JointType, MotorJointDef,
    ParallelJointDef, PrismaticJointDef, RevoluteJointDef, Sphere, SphericalJointDef, WeldJointDef,
    WheelJointDef, World,
};

fn foundation() -> &'static boxddd::Foundation {
    boxddd::Foundation::initialize_default().unwrap()
}

fn body_pair() -> (World, BodyId, BodyId) {
    let foundation = foundation();
    let mut world = foundation.create_world(foundation.world_def()).unwrap();
    let a = world
        .create_body(
            foundation
                .body_def_builder()
                .body_type(BodyType::Dynamic)
                .position([-0.5, 0.0, 0.0])
                .build(),
        )
        .unwrap();
    let b = world
        .create_body(
            foundation
                .body_def_builder()
                .body_type(BodyType::Dynamic)
                .position([0.5, 0.0, 0.0])
                .build(),
        )
        .unwrap();
    (world, a, b)
}

fn contains_joint(joints: &[JointId], joint: JointId) -> bool {
    joints.contains(&joint)
}

#[test]
fn creates_every_joint_family_and_enumerates_body_joints() {
    let (mut world, a, b) = body_pair();

    let joints = [
        (
            world.create_joint(ParallelJointDef::new(a, b)).unwrap(),
            JointType::Parallel,
        ),
        (
            world
                .create_joint(DistanceJointDef::new(a, b).length(1.0))
                .unwrap(),
            JointType::Distance,
        ),
        (
            world.create_joint(FilterJointDef::new(a, b)).unwrap(),
            JointType::Filter,
        ),
        (
            world.create_joint(MotorJointDef::new(a, b)).unwrap(),
            JointType::Motor,
        ),
        (
            world.create_joint(PrismaticJointDef::new(a, b)).unwrap(),
            JointType::Prismatic,
        ),
        (
            world.create_joint(RevoluteJointDef::new(a, b)).unwrap(),
            JointType::Revolute,
        ),
        (
            world.create_joint(SphericalJointDef::new(a, b)).unwrap(),
            JointType::Spherical,
        ),
        (
            world.create_joint(WeldJointDef::new(a, b)).unwrap(),
            JointType::Weld,
        ),
        (
            world.create_joint(WheelJointDef::new(a, b)).unwrap(),
            JointType::Wheel,
        ),
        (
            world
                .create_joint(boxddd::MotionLockJointDef::new(a, b))
                .unwrap(),
            JointType::MotionLock,
        ),
        (
            world
                .create_joint(boxddd::MoverJointDef::new(a, b))
                .unwrap(),
            JointType::Mover,
        ),
        (
            world.create_joint(boxddd::PogoJointDef::new(a, b)).unwrap(),
            JointType::Pogo,
        ),
        (
            world.create_joint(boxddd::TireJointDef::new(a, b)).unwrap(),
            JointType::Tire,
        ),
    ];

    for (joint, expected_type) in joints {
        assert_eq!(world.contains_joint(joint), Ok(true));
        assert_eq!(world.joint_type(joint).unwrap(), expected_type);
        assert_eq!(world.joint_body_a(joint).unwrap(), a);
        assert_eq!(world.joint_body_b(joint).unwrap(), b);
    }

    let body_a_joints = world.body_joints(a).unwrap();
    let body_b_joints = world.body_joints(b).unwrap();
    for (joint, _) in joints {
        assert!(contains_joint(&body_a_joints, joint));
        assert!(contains_joint(&body_b_joints, joint));
    }

    let removed = joints[0].0;
    world.destroy_joint(removed, true).unwrap();
    assert_eq!(world.contains_joint(removed), Ok(false));
    assert_eq!(
        world.joint_type(removed).unwrap_err(),
        Error::StaleHandle {
            kind: HandleKind::Joint,
        }
    );
    assert!(!contains_joint(&world.body_joints(a).unwrap(), removed));
}

#[test]
fn create_joint_rejects_invalid_stale_and_wrong_world_bodies() {
    let foundation = foundation();
    let (mut world, a, b) = body_pair();
    let stale = world
        .create_body(
            foundation
                .body_def_builder()
                .body_type(BodyType::Dynamic)
                .build(),
        )
        .unwrap();
    world.destroy_body(stale).unwrap();

    assert_eq!(
        world
            .create_joint(DistanceJointDef::new(stale, b).length(1.0))
            .unwrap_err(),
        Error::StaleHandle {
            kind: HandleKind::Body,
        }
    );
    assert_eq!(
        world
            .create_joint(DistanceJointDef::new(a, a).length(1.0))
            .unwrap_err(),
        Error::InvalidValue {
            context: "joint.bodies",
            reason: InvalidValueReason::InvalidCombination,
        }
    );

    let mut other_world = foundation.create_world(foundation.world_def()).unwrap();
    let other_body = other_world
        .create_body(
            foundation
                .body_def_builder()
                .body_type(BodyType::Dynamic)
                .build(),
        )
        .unwrap();
    assert_eq!(
        world
            .create_joint(DistanceJointDef::new(a, other_body).length(1.0))
            .unwrap_err(),
        Error::ForeignHandle {
            kind: HandleKind::Body,
        }
    );
}

#[test]
fn world_rejects_foreign_joint_handles() {
    let (mut world, _, _) = body_pair();
    let (mut other_world, a, b) = body_pair();
    let foreign_joint = other_world
        .create_joint(DistanceJointDef::new(a, b).length(1.0))
        .unwrap();

    assert_eq!(
        world.joint_type(foreign_joint).unwrap_err(),
        Error::ForeignHandle {
            kind: HandleKind::Joint,
        }
    );
    assert_eq!(
        world.destroy_joint(foreign_joint, true).unwrap_err(),
        Error::ForeignHandle {
            kind: HandleKind::Joint,
        }
    );
    assert_eq!(world.contains_joint(foreign_joint), Ok(false));
    assert_eq!(other_world.contains_joint(foreign_joint), Ok(true));
    assert_eq!(
        other_world.joint_type(foreign_joint).unwrap(),
        JointType::Distance
    );
}

#[test]
fn distance_joint_keeps_a_simple_scene_within_a_coarse_bound() {
    let foundation = foundation();
    let mut world = foundation
        .create_world(
            foundation
                .world_def_builder()
                .gravity([0.0, 0.0, 0.0])
                .build(),
        )
        .unwrap();
    let anchor = world
        .create_body(
            foundation
                .body_def_builder()
                .position([0.0, 0.0, 0.0])
                .build(),
        )
        .unwrap();
    let body = world
        .create_body(
            foundation
                .body_def_builder()
                .body_type(BodyType::Dynamic)
                .position([1.0, 0.0, 0.0])
                .build(),
        )
        .unwrap();
    world
        .create_sphere_shape(
            body,
            &foundation.shape_def_builder().density(1.0).build(),
            &Sphere::new([0.0, 0.0, 0.0], 0.25),
        )
        .unwrap();
    let joint = world
        .create_joint(DistanceJointDef::new(anchor, body).length(1.0))
        .unwrap();

    world
        .apply_force_to_center(body, [250.0, 0.0, 0.0], true)
        .unwrap();
    for _ in 0..120 {
        world.step(1.0 / 60.0, 4).unwrap().into_result().unwrap();
    }

    let length = world.distance_joint_current_length(joint).unwrap();
    assert!(length < 1.5, "distance joint stretched too far: {length}");
}

#[test]
fn new_joint_families_validate_and_round_trip_controls() -> boxddd::Result<()> {
    use boxddd::{Axis, MotionLockJointDef, MoverJointDef, PogoJointDef, TireJointDef, Vec3};
    let (mut world, a, b) = body_pair();
    let mut lock = MotionLockJointDef::new(a, b);
    lock.lock_linear_x = true;
    let joint = world.create_joint(lock)?;
    assert!(
        world
            .joint(joint)?
            .motion_lock_linear_lock_enabled(Axis::X)?
    );
    world
        .joint_mut(joint)?
        .enable_motion_lock_angular_lock(true)?;
    assert!(world.joint(joint)?.motion_lock_angular_lock_enabled()?);
    assert!(world.joint(joint)?.mover_linear_velocity().is_err());
    world.destroy_joint(joint, true)?;
    assert!(world.joint_mut(joint).is_err());

    let mut mover = MoverJointDef::new(a, b);
    mover.max_force = -1.0;
    assert!(world.create_joint(mover).is_err());
    mover.max_force = 40.0;
    let joint = world.create_joint(mover)?;
    let velocity = Vec3::new(1.0, 2.0, 3.0);
    world
        .joint_mut(joint)?
        .set_mover_linear_velocity(velocity)?;
    assert_eq!(world.joint(joint)?.mover_linear_velocity()?, velocity);
    assert!(world.joint(joint)?.is_awake()?);
    world.destroy_joint(joint, true)?;

    let mut pogo = PogoJointDef::new(a, b);
    pogo.normal = Vec3::ZERO;
    assert!(world.create_joint(pogo).is_err());
    pogo.normal = Vec3::new(0.0, 1.0, 0.0);
    let joint = world.create_joint(pogo)?;
    let normal = [0.0, 1.0 + 20.0 * f32::EPSILON, 0.0];
    world.set_pogo_joint_normal(joint, normal)?;
    let round_trip = world.pogo_joint_normal(joint)?;
    world.joint_mut(joint)?.set_pogo_normal(round_trip)?;
    world.joint_mut(joint)?.set_pogo_rest_length(0.8)?;
    assert_eq!(world.joint(joint)?.pogo_rest_length()?, 0.8);
    world.destroy_joint(joint, true)?;

    let mut tire = TireJointDef::new(a, b);
    tire.half_width = tire.radius + 1.0;
    assert!(world.create_joint(tire).is_err());
    tire.half_width = 0.1;
    let joint = world.create_joint(tire)?;
    world.set_tire_joint_contact(joint, [0.; 3], normal)?;
    let round_trip = world.tire_joint_normal(joint)?;
    world
        .joint_mut(joint)?
        .set_tire_contact([0.; 3], round_trip)?;
    world.joint_mut(joint)?.set_tire_brake_force(20.0)?;
    assert_eq!(world.joint(joint)?.tire_brake_force()?, 20.0);
    world.destroy_body(a)?;
    assert!(!world.contains_joint(joint)?);
    assert!(world.body(b)?.joints()?.is_empty());
    Ok(())
}
