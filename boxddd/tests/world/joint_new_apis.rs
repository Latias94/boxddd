use boxddd::{
    BodyId, BodyType, DistanceJointDef, MotorJointDef, ParallelJointDef, PrismaticJointDef, Quat,
    RevoluteJointDef, SphericalJointDef, Vec3, WeldJointDef, WheelJointDef, World,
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

fn assert_close(a: f32, b: f32) {
    assert!((a - b).abs() < 1.0e-5, "{a} != {b}");
}

fn assert_vec3_close(actual: Vec3, expected: Vec3) {
    assert_close(actual.x, expected.x);
    assert_close(actual.y, expected.y);
    assert_close(actual.z, expected.z);
}

fn assert_quat_close(actual: Quat, expected: Quat) {
    assert_vec3_close(actual.v, expected.v);
    assert_close(actual.s, expected.s);
}

#[test]
fn parallel_and_distance_runtime_apis_round_trip() {
    let (mut world, a, b) = body_pair();
    let parallel = world.create_joint(ParallelJointDef::new(a, b)).unwrap();
    world
        .set_parallel_joint_spring_hertz(parallel, 6.0)
        .unwrap();
    world
        .set_parallel_joint_spring_damping_ratio(parallel, 0.7)
        .unwrap();
    world.set_parallel_joint_max_torque(parallel, 20.0).unwrap();
    assert_close(world.parallel_joint_spring_hertz(parallel).unwrap(), 6.0);
    assert_close(
        world.parallel_joint_spring_damping_ratio(parallel).unwrap(),
        0.7,
    );
    assert_close(world.parallel_joint_max_torque(parallel).unwrap(), 20.0);

    let distance = world
        .create_joint(DistanceJointDef::new(a, b).length(1.0))
        .unwrap();
    world.set_distance_joint_length(distance, 1.25).unwrap();
    world.enable_distance_joint_spring(distance, true).unwrap();
    world
        .set_distance_joint_spring_force_range(distance, -2.0, 3.0)
        .unwrap();
    world
        .set_distance_joint_spring_hertz(distance, 5.0)
        .unwrap();
    world
        .set_distance_joint_spring_damping_ratio(distance, 0.6)
        .unwrap();
    world.enable_distance_joint_limit(distance, true).unwrap();
    world
        .set_distance_joint_length_range(distance, 0.75, 1.5)
        .unwrap();
    world.enable_distance_joint_motor(distance, true).unwrap();
    world.set_distance_joint_motor_speed(distance, 0.4).unwrap();
    world
        .set_distance_joint_max_motor_force(distance, 8.0)
        .unwrap();

    assert_close(world.distance_joint_length(distance).unwrap(), 1.25);
    assert!(world.distance_joint_spring_enabled(distance).unwrap());
    assert_eq!(
        world.distance_joint_spring_force_range(distance).unwrap(),
        (-2.0, 3.0)
    );
    assert_close(world.distance_joint_spring_hertz(distance).unwrap(), 5.0);
    assert_close(
        world.distance_joint_spring_damping_ratio(distance).unwrap(),
        0.6,
    );
    assert!(world.distance_joint_limit_enabled(distance).unwrap());
    assert_close(world.distance_joint_min_length(distance).unwrap(), 0.75);
    assert_close(world.distance_joint_max_length(distance).unwrap(), 1.5);
    assert!(world.distance_joint_current_length(distance).unwrap() >= 0.0);
    assert!(world.distance_joint_motor_enabled(distance).unwrap());
    assert_close(world.distance_joint_motor_speed(distance).unwrap(), 0.4);
    assert_close(world.distance_joint_max_motor_force(distance).unwrap(), 8.0);
    assert!(
        world
            .distance_joint_motor_force(distance)
            .unwrap()
            .is_finite()
    );
}

#[test]
fn motor_prismatic_and_revolute_runtime_apis_round_trip() {
    let (mut world, a, b) = body_pair();
    let motor = world.create_joint(MotorJointDef::new(a, b)).unwrap();
    world
        .set_motor_joint_linear_velocity(motor, [1.0, 2.0, 3.0])
        .unwrap();
    world
        .set_motor_joint_angular_velocity(motor, [0.1, 0.2, 0.3])
        .unwrap();
    world
        .set_motor_joint_max_velocity_force(motor, 11.0)
        .unwrap();
    world
        .set_motor_joint_max_velocity_torque(motor, 12.0)
        .unwrap();
    world.set_motor_joint_linear_hertz(motor, 13.0).unwrap();
    world
        .set_motor_joint_linear_damping_ratio(motor, 0.8)
        .unwrap();
    world.set_motor_joint_angular_hertz(motor, 14.0).unwrap();
    world
        .set_motor_joint_angular_damping_ratio(motor, 0.9)
        .unwrap();
    world.set_motor_joint_max_spring_force(motor, 15.0).unwrap();
    world
        .set_motor_joint_max_spring_torque(motor, 16.0)
        .unwrap();
    assert_vec3_close(
        world.motor_joint_linear_velocity(motor).unwrap(),
        Vec3::new(1.0, 2.0, 3.0),
    );
    assert_vec3_close(
        world.motor_joint_angular_velocity(motor).unwrap(),
        Vec3::new(0.1, 0.2, 0.3),
    );
    assert_close(world.motor_joint_max_velocity_force(motor).unwrap(), 11.0);
    assert_close(world.motor_joint_max_velocity_torque(motor).unwrap(), 12.0);
    assert_close(world.motor_joint_linear_hertz(motor).unwrap(), 13.0);
    assert_close(world.motor_joint_linear_damping_ratio(motor).unwrap(), 0.8);
    assert_close(world.motor_joint_angular_hertz(motor).unwrap(), 14.0);
    assert_close(world.motor_joint_angular_damping_ratio(motor).unwrap(), 0.9);
    assert_close(world.motor_joint_max_spring_force(motor).unwrap(), 15.0);
    assert_close(world.motor_joint_max_spring_torque(motor).unwrap(), 16.0);

    let prismatic = world.create_joint(PrismaticJointDef::new(a, b)).unwrap();
    world
        .enable_prismatic_joint_spring(prismatic, true)
        .unwrap();
    world
        .set_prismatic_joint_spring_hertz(prismatic, 4.0)
        .unwrap();
    world
        .set_prismatic_joint_spring_damping_ratio(prismatic, 0.5)
        .unwrap();
    world
        .set_prismatic_joint_target_translation(prismatic, 0.25)
        .unwrap();
    world.enable_prismatic_joint_limit(prismatic, true).unwrap();
    world
        .set_prismatic_joint_limits(prismatic, -0.25, 0.75)
        .unwrap();
    world.enable_prismatic_joint_motor(prismatic, true).unwrap();
    world
        .set_prismatic_joint_motor_speed(prismatic, 0.2)
        .unwrap();
    world
        .set_prismatic_joint_max_motor_force(prismatic, 6.0)
        .unwrap();
    assert!(world.prismatic_joint_spring_enabled(prismatic).unwrap());
    assert_close(world.prismatic_joint_spring_hertz(prismatic).unwrap(), 4.0);
    assert_close(
        world
            .prismatic_joint_spring_damping_ratio(prismatic)
            .unwrap(),
        0.5,
    );
    assert_close(
        world.prismatic_joint_target_translation(prismatic).unwrap(),
        0.25,
    );
    assert!(world.prismatic_joint_limit_enabled(prismatic).unwrap());
    assert_close(world.prismatic_joint_lower_limit(prismatic).unwrap(), -0.25);
    assert_close(world.prismatic_joint_upper_limit(prismatic).unwrap(), 0.75);
    assert!(world.prismatic_joint_motor_enabled(prismatic).unwrap());
    assert_close(world.prismatic_joint_motor_speed(prismatic).unwrap(), 0.2);
    assert_close(
        world.prismatic_joint_max_motor_force(prismatic).unwrap(),
        6.0,
    );
    assert!(
        world
            .prismatic_joint_motor_force(prismatic)
            .unwrap()
            .is_finite()
    );
    assert!(
        world
            .prismatic_joint_translation(prismatic)
            .unwrap()
            .is_finite()
    );
    assert!(world.prismatic_joint_speed(prismatic).unwrap().is_finite());

    let revolute = world.create_joint(RevoluteJointDef::new(a, b)).unwrap();
    world.enable_revolute_joint_spring(revolute, true).unwrap();
    world
        .set_revolute_joint_spring_hertz(revolute, 7.0)
        .unwrap();
    world
        .set_revolute_joint_spring_damping_ratio(revolute, 0.45)
        .unwrap();
    world
        .set_revolute_joint_target_angle(revolute, 0.1)
        .unwrap();
    world.enable_revolute_joint_limit(revolute, true).unwrap();
    world
        .set_revolute_joint_limits(revolute, -0.5, 0.5)
        .unwrap();
    world.enable_revolute_joint_motor(revolute, true).unwrap();
    world.set_revolute_joint_motor_speed(revolute, 0.3).unwrap();
    world
        .set_revolute_joint_max_motor_torque(revolute, 9.0)
        .unwrap();
    assert!(world.revolute_joint_spring_enabled(revolute).unwrap());
    assert_close(world.revolute_joint_spring_hertz(revolute).unwrap(), 7.0);
    assert_close(
        world.revolute_joint_spring_damping_ratio(revolute).unwrap(),
        0.45,
    );
    assert_close(world.revolute_joint_target_angle(revolute).unwrap(), 0.1);
    assert!(world.revolute_joint_angle(revolute).unwrap().is_finite());
    assert!(world.revolute_joint_limit_enabled(revolute).unwrap());
    assert_close(world.revolute_joint_lower_limit(revolute).unwrap(), -0.5);
    assert_close(world.revolute_joint_upper_limit(revolute).unwrap(), 0.5);
    assert!(world.revolute_joint_motor_enabled(revolute).unwrap());
    assert_close(world.revolute_joint_motor_speed(revolute).unwrap(), 0.3);
    assert!(
        world
            .revolute_joint_motor_torque(revolute)
            .unwrap()
            .is_finite()
    );
    assert_close(
        world.revolute_joint_max_motor_torque(revolute).unwrap(),
        9.0,
    );
}

#[test]
fn spherical_weld_and_wheel_runtime_apis_round_trip() {
    let (mut world, a, b) = body_pair();
    let spherical = world.create_joint(SphericalJointDef::new(a, b)).unwrap();
    let target_rotation = Quat::new(Vec3::new(0.0, 0.38268343, 0.0), 0.9238795);
    world
        .enable_spherical_joint_cone_limit(spherical, true)
        .unwrap();
    world
        .set_spherical_joint_cone_limit(spherical, 0.6)
        .unwrap();
    world
        .enable_spherical_joint_twist_limit(spherical, true)
        .unwrap();
    world
        .set_spherical_joint_twist_limits(spherical, -0.4, 0.4)
        .unwrap();
    world
        .enable_spherical_joint_spring(spherical, true)
        .unwrap();
    world
        .set_spherical_joint_spring_hertz(spherical, 3.0)
        .unwrap();
    world
        .set_spherical_joint_spring_damping_ratio(spherical, 0.65)
        .unwrap();
    world
        .set_spherical_joint_target_rotation(spherical, target_rotation)
        .unwrap();
    world.enable_spherical_joint_motor(spherical, true).unwrap();
    world
        .set_spherical_joint_motor_velocity(spherical, [0.1, 0.2, 0.3])
        .unwrap();
    world
        .set_spherical_joint_max_motor_torque(spherical, 17.0)
        .unwrap();
    assert!(world.spherical_joint_cone_limit_enabled(spherical).unwrap());
    assert_close(world.spherical_joint_cone_limit(spherical).unwrap(), 0.6);
    assert!(
        world
            .spherical_joint_cone_angle(spherical)
            .unwrap()
            .is_finite()
    );
    assert!(
        world
            .spherical_joint_twist_limit_enabled(spherical)
            .unwrap()
    );
    assert_close(
        world.spherical_joint_lower_twist_limit(spherical).unwrap(),
        -0.4,
    );
    assert_close(
        world.spherical_joint_upper_twist_limit(spherical).unwrap(),
        0.4,
    );
    assert!(
        world
            .spherical_joint_twist_angle(spherical)
            .unwrap()
            .is_finite()
    );
    assert!(world.spherical_joint_spring_enabled(spherical).unwrap());
    assert_close(world.spherical_joint_spring_hertz(spherical).unwrap(), 3.0);
    assert_close(
        world
            .spherical_joint_spring_damping_ratio(spherical)
            .unwrap(),
        0.65,
    );
    assert_quat_close(
        world.spherical_joint_target_rotation(spherical).unwrap(),
        target_rotation,
    );
    assert!(world.spherical_joint_motor_enabled(spherical).unwrap());
    assert_vec3_close(
        world.spherical_joint_motor_velocity(spherical).unwrap(),
        Vec3::new(0.1, 0.2, 0.3),
    );
    assert!(
        world
            .spherical_joint_motor_torque(spherical)
            .unwrap()
            .is_valid()
    );
    assert_close(
        world.spherical_joint_max_motor_torque(spherical).unwrap(),
        17.0,
    );

    let weld = world.create_joint(WeldJointDef::new(a, b)).unwrap();
    world.set_weld_joint_linear_hertz(weld, 2.0).unwrap();
    world
        .set_weld_joint_linear_damping_ratio(weld, 0.4)
        .unwrap();
    world.set_weld_joint_angular_hertz(weld, 2.5).unwrap();
    world
        .set_weld_joint_angular_damping_ratio(weld, 0.55)
        .unwrap();
    assert_close(world.weld_joint_linear_hertz(weld).unwrap(), 2.0);
    assert_close(world.weld_joint_linear_damping_ratio(weld).unwrap(), 0.4);
    assert_close(world.weld_joint_angular_hertz(weld).unwrap(), 2.5);
    assert_close(world.weld_joint_angular_damping_ratio(weld).unwrap(), 0.55);

    let wheel = world.create_joint(WheelJointDef::new(a, b)).unwrap();
    world.enable_wheel_joint_suspension(wheel, true).unwrap();
    world.set_wheel_joint_suspension_hertz(wheel, 8.0).unwrap();
    world
        .set_wheel_joint_suspension_damping_ratio(wheel, 0.6)
        .unwrap();
    world
        .enable_wheel_joint_suspension_limit(wheel, true)
        .unwrap();
    world
        .set_wheel_joint_suspension_limits(wheel, -0.2, 0.4)
        .unwrap();
    world.enable_wheel_joint_spin_motor(wheel, true).unwrap();
    world.set_wheel_joint_spin_motor_speed(wheel, 5.0).unwrap();
    world.set_wheel_joint_max_spin_torque(wheel, 18.0).unwrap();
    world.enable_wheel_joint_steering(wheel, true).unwrap();
    world.set_wheel_joint_steering_hertz(wheel, 9.0).unwrap();
    world
        .set_wheel_joint_steering_damping_ratio(wheel, 0.7)
        .unwrap();
    world
        .set_wheel_joint_max_steering_torque(wheel, 19.0)
        .unwrap();
    world
        .enable_wheel_joint_steering_limit(wheel, true)
        .unwrap();
    world
        .set_wheel_joint_steering_limits(wheel, -0.3, 0.3)
        .unwrap();
    world
        .set_wheel_joint_target_steering_angle(wheel, 0.2)
        .unwrap();

    assert!(world.wheel_joint_suspension_enabled(wheel).unwrap());
    assert_close(world.wheel_joint_suspension_hertz(wheel).unwrap(), 8.0);
    assert_close(
        world.wheel_joint_suspension_damping_ratio(wheel).unwrap(),
        0.6,
    );
    assert!(world.wheel_joint_suspension_limit_enabled(wheel).unwrap());
    assert_close(
        world.wheel_joint_lower_suspension_limit(wheel).unwrap(),
        -0.2,
    );
    assert_close(
        world.wheel_joint_upper_suspension_limit(wheel).unwrap(),
        0.4,
    );
    assert!(world.wheel_joint_spin_motor_enabled(wheel).unwrap());
    assert_close(world.wheel_joint_spin_motor_speed(wheel).unwrap(), 5.0);
    assert_close(world.wheel_joint_max_spin_torque(wheel).unwrap(), 18.0);
    assert!(world.wheel_joint_spin_speed(wheel).unwrap().is_finite());
    assert!(world.wheel_joint_spin_torque(wheel).unwrap().is_finite());
    assert!(world.wheel_joint_steering_enabled(wheel).unwrap());
    assert_close(world.wheel_joint_steering_hertz(wheel).unwrap(), 9.0);
    assert_close(
        world.wheel_joint_steering_damping_ratio(wheel).unwrap(),
        0.7,
    );
    assert_close(world.wheel_joint_max_steering_torque(wheel).unwrap(), 19.0);
    assert!(world.wheel_joint_steering_limit_enabled(wheel).unwrap());
    assert_close(world.wheel_joint_lower_steering_limit(wheel).unwrap(), -0.3);
    assert_close(world.wheel_joint_upper_steering_limit(wheel).unwrap(), 0.3);
    assert_close(world.wheel_joint_target_steering_angle(wheel).unwrap(), 0.2);
    assert!(world.wheel_joint_steering_angle(wheel).unwrap().is_finite());
    assert!(
        world
            .wheel_joint_steering_torque(wheel)
            .unwrap()
            .is_finite()
    );
}

fn assert_angle(actual: f32, expected: f32) {
    // Box3D uses a polynomial approximation for atan2 in its angle queries.
    assert!((actual - expected).abs() < 1e-4, "{actual} != {expected}");
}

fn z_rotation(degrees: f32) -> Quat {
    let (sin, cos) = (0.5 * degrees.to_radians()).sin_cos();
    Quat::new(Vec3::new(0., 0., sin), cos)
}

#[test]
fn rigid_weld_measures_relative_frame_rotation() -> boxddd::Result<()> {
    use boxddd::Transform;
    let (mut world, a, b) = body_pair();
    world.set_body_transform(a, Vec3::ZERO, Quat::IDENTITY)?;
    world.set_body_transform(b, Vec3::ZERO, z_rotation(90.))?;
    let weld = world.create_joint(
        WeldJointDef::new(a, b)
            .angular_tuning(0., 0.)
            .local_frame_a(Transform::IDENTITY)
            .local_frame_b(Transform::new(Vec3::ZERO, z_rotation(-90.))),
    )?;
    assert_angle(world.joint_angular_separation(weld)?, 0.);
    world.set_body_transform(b, Vec3::ZERO, z_rotation(120.))?;
    assert_angle(world.joint_angular_separation(weld)?, 30_f32.to_radians());
    Ok(())
}

#[test]
fn angular_separation_uses_both_local_frames_for_constrained_swing() -> boxddd::Result<()> {
    use boxddd::Transform;
    let (mut world, a, b) = body_pair();
    let x_rotation = |degrees: f32| {
        let (sin, cos) = (0.5 * degrees.to_radians()).sin_cos();
        Quat::new(Vec3::new(sin, 0., 0.), cos)
    };
    let fa = Transform::new(Vec3::ZERO, x_rotation(45.));
    let fb = Transform::new(Vec3::ZERO, x_rotation(-45.));
    let joints = [
        world.create_joint(
            RevoluteJointDef::new(a, b)
                .local_frame_a(fa)
                .local_frame_b(fb),
        )?,
        world.create_joint(
            PrismaticJointDef::new(a, b)
                .local_frame_a(fa)
                .local_frame_b(fb),
        )?,
        world.create_joint(
            SphericalJointDef::new(a, b)
                .cone_limit(true, 0.)
                .local_frame_a(fa)
                .local_frame_b(fb),
        )?,
        world.create_joint(
            ParallelJointDef::new(a, b)
                .local_frame_a(fa)
                .local_frame_b(fb),
        )?,
    ];
    for angle in [90_f32, 120.] {
        world.set_body_transform(b, Vec3::ZERO, x_rotation(angle))?;
        for joint in joints {
            assert_angle(
                world.joint_angular_separation(joint)?,
                (angle - 90.).to_radians(),
            );
        }
    }
    Ok(())
}

#[test]
fn sliding_joints_measure_both_perpendicular_axes_in_frame_a() -> boxddd::Result<()> {
    use boxddd::Transform;
    let (mut world, a, b) = body_pair();
    world.set_body_transform(a, Vec3::ZERO, Quat::IDENTITY)?;
    let frame = Transform::new(Vec3::ZERO, z_rotation(90.));
    let slider = world.create_joint(
        PrismaticJointDef::new(a, b)
            .local_frame_a(frame)
            .local_frame_b(frame),
    )?;
    let wheel = world.create_joint(
        WheelJointDef::new(a, b)
            .local_frame_a(frame)
            .local_frame_b(frame),
    )?;
    // Local X, Y, Z map to world +Y, -X, +Z respectively.
    for (position, separation) in [
        ([0_f32, 2., 0.], 0.),
        ([-3., 0., 0.], 3.),
        ([0., 0., 4.], 4.),
        ([-3., 2., 4.], 5.),
    ] {
        world.set_body_transform(b, position, Quat::IDENTITY)?;
        for joint in [slider, wheel] {
            assert_close(world.joint_linear_separation(joint)?, separation);
        }
    }
    Ok(())
}

#[test]
fn constrained_rotation_uses_the_shortest_quaternion_arc() -> boxddd::Result<()> {
    use boxddd::Transform;
    let (mut world, body_a, body_b) = body_pair();
    let frame = Transform::new(Vec3::ZERO, Quat::new(Vec3::ZERO, -1.));
    let prismatic =
        world.create_joint(PrismaticJointDef::new(body_a, body_b).local_frame_b(frame))?;
    let weld = world.create_joint(
        WeldJointDef::new(body_a, body_b)
            .angular_tuning(0., 0.)
            .local_frame_b(frame),
    )?;
    for joint in [prismatic, weld] {
        assert_angle(world.joint_angular_separation(joint)?, 0.);
    }
    Ok(())
}

#[test]
fn hinge_separation_counts_swing_and_only_excess_twist() -> boxddd::Result<()> {
    use boxddd::Transform;
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};
    let (mut world, body_a, body_b) = body_pair();
    let mixed = Transform::new(Vec3::ZERO, Quat::new([0.5; 3].into(), 0.5));
    let parallel =
        world.create_joint(ParallelJointDef::new(body_a, body_b).local_frame_b(mixed))?;
    let hinge = world.create_joint(RevoluteJointDef::new(body_a, body_b).local_frame_b(mixed))?;
    for joint in [parallel, hinge] {
        assert_angle(world.joint_angular_separation(joint)?, FRAC_PI_2);
    }
    let limited = world.create_joint(
        RevoluteJointDef::new(body_a, body_b)
            .limit(true, -FRAC_PI_4, FRAC_PI_4)
            .local_frame_b(Transform::new(Vec3::ZERO, z_rotation(90.))),
    )?;
    assert_angle(world.joint_angular_separation(limited)?, FRAC_PI_4);
    Ok(())
}
