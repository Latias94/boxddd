use boxddd::error::{HandleKind, InvalidValueReason};
use boxddd::{
    BodyId, BodyType, DistanceJointDef, Error, Foundation, MassData, Matrix3, QueryFilter,
    ShapeProxy, Sphere, Vec3, World,
};

fn foundation() -> &'static Foundation {
    Foundation::initialize_default().unwrap()
}

fn free_sphere(kind: BodyType, linear: Vec3, angular: Vec3) -> boxddd::Result<(World, BodyId)> {
    let f = foundation();
    let mut world = f.create_world(
        f.world_def_builder()
            .gravity(Vec3::ZERO)
            .enable_continuous(false)
            .build(),
    )?;
    let body = world.create_body(
        f.body_def_builder()
            .body_type(kind)
            .linear_velocity(linear)
            .angular_velocity(angular)
            .linear_damping(0.)
            .angular_damping(0.)
            .allow_fast_rotation(false)
            .build(),
    )?;
    world.create_sphere_shape(body, &f.shape_def(), &Sphere::new(Vec3::ZERO, 1.))?;
    assert!(world.body_awake(body)?);
    Ok((world, body))
}

fn unit_mass(center: Vec3) -> MassData {
    MassData {
        mass: 1.,
        center,
        inertia: Matrix3 {
            cx: Vec3::X,
            cy: Vec3::Y,
            cz: Vec3::Z,
        },
    }
}

#[test]
fn world_runtime_tuning_and_metrics_are_safe() {
    let foundation = foundation();
    let mut world = foundation
        .create_world(
            foundation
                .world_def_builder()
                .gravity([0.0, -9.8, 0.0])
                .build(),
        )
        .unwrap();

    world.enable_sleeping(false).unwrap();
    assert!(!world.sleeping_enabled().unwrap());
    world.enable_sleeping(true).unwrap();
    assert!(world.sleeping_enabled().unwrap());

    world.enable_continuous(false).unwrap();
    assert!(!world.continuous_enabled().unwrap());
    world.enable_continuous(true).unwrap();
    assert!(world.continuous_enabled().unwrap());

    world.enable_warm_starting(false).unwrap();
    assert!(!world.warm_starting_enabled().unwrap());
    world.enable_warm_starting(true).unwrap();
    assert!(world.warm_starting_enabled().unwrap());

    world.enable_speculative(true).unwrap();
    world.set_restitution_threshold(2.0).unwrap();
    assert_eq!(world.restitution_threshold().unwrap(), 2.0);
    world.set_hit_event_threshold(3.0).unwrap();
    assert_eq!(world.hit_event_threshold().unwrap(), 3.0);
    world.set_contact_tuning(60.0, 0.7, 10.0).unwrap();
    world.set_contact_recycle_distance(0.02).unwrap();
    assert_eq!(world.contact_recycle_distance().unwrap(), 0.02);
    world.set_maximum_linear_speed(120.0).unwrap();
    assert_eq!(world.maximum_linear_speed().unwrap(), 120.0);
    world.set_worker_count(0).unwrap();
    assert!(world.worker_count().unwrap() >= 0);

    let counters = world.counters().unwrap();
    assert_eq!(counters.body_count, 0);
    let profile = world.profile().unwrap();
    assert!(profile.step >= 0.0);
    let capacity = world.max_capacity().unwrap();
    assert!(capacity.dynamic_body_count >= 0);
}

#[test]
fn overflowing_impulses_and_forces_leave_the_body_unchanged() -> boxddd::Result<()> {
    use boxddd::Pos;
    let foundation = foundation();
    let mut world =
        foundation.create_world(foundation.world_def_builder().gravity(Vec3::ZERO).build())?;
    let body = world.create_body(
        foundation
            .body_def_builder()
            .body_type(BodyType::Dynamic)
            .build(),
    )?;
    world.create_sphere_shape(
        body,
        &foundation.shape_def_builder().density(1.).build(),
        &Sphere::new(Vec3::ZERO, 0.5),
    )?;
    assert!(world.body_awake(body)?);
    let huge = Vec3::new(f32::MAX, 0., 0.);
    let point = Pos::from(huge);
    for (index, result) in [
        world.apply_linear_impulse_to_center(body, huge, true),
        world.apply_linear_impulse_to_center(body, [1e20, 0., 0.], true),
        world.apply_linear_impulse(body, huge, Pos::ZERO, true),
        world.apply_linear_impulse(body, [0., 2., 0.], point, true),
        world.apply_linear_impulse(body, Vec3::Y, point, true),
        world.apply_angular_impulse(body, huge, true),
        world.apply_angular_impulse(body, [2e36, 0., 0.], true),
        world.apply_force(body, [0., 2., 0.], point, true),
        world.apply_force_to_center(body, huge, true),
        world.apply_torque(body, huge, true),
    ]
    .into_iter()
    .enumerate()
    {
        assert!(
            matches!(result, Err(Error::InvalidValue { .. })),
            "load {index}: {result:?}"
        );
    }
    assert_eq!(world.body_linear_velocity(body)?, Vec3::ZERO);
    assert_eq!(world.body_angular_velocity(body)?, Vec3::ZERO);
    world.step(1. / 60., 4)?.into_result()?;
    assert_eq!(world.body_linear_velocity(body)?, Vec3::ZERO);
    assert_eq!(world.body_angular_velocity(body)?, Vec3::ZERO);
    world.set_body_awake(body, false)?;
    world.apply_linear_impulse_to_center(body, huge, false)?;
    assert!(matches!(
        world.apply_linear_impulse_to_center(body, huge, true),
        Err(Error::InvalidValue { .. })
    ));
    assert!(!world.body_awake(body)?);
    Ok(())
}

#[test]
fn body_runtime_setters_getters_and_buffers_work() {
    let foundation = foundation();
    let mut world = foundation
        .create_world(
            foundation
                .world_def_builder()
                .gravity([0.0, -9.8, 0.0])
                .build(),
        )
        .unwrap();
    let body = world
        .create_body(
            foundation
                .body_def_builder()
                .body_type(BodyType::Dynamic)
                .position([0.0, 3.0, 0.0])
                .build(),
        )
        .unwrap();
    let shape = world
        .create_sphere_shape(
            body,
            &foundation.shape_def_builder().density(1.0).build(),
            &Sphere::new([0.0, 0.0, 0.0], 0.5),
        )
        .unwrap();

    assert_eq!(world.body_type(body).unwrap(), BodyType::Dynamic);
    world.set_body_name(body, "runtime-body").unwrap();
    assert_eq!(
        world.body_name(body).unwrap().as_deref(),
        Some("runtime-body")
    );
    world.set_body_fast_rotation_allowed(body, true).unwrap();
    assert!(world.body_fast_rotation_allowed(body).unwrap());
    world.set_shape_name(shape, "runtime-shape").unwrap();
    assert_eq!(world.shape_name(shape).unwrap(), "runtime-shape");

    world
        .set_body_transform(body, [1.0, 4.0, 2.0], Default::default())
        .unwrap();
    assert_eq!(world.body_position(body).unwrap().x, 1.0);
    assert_eq!(world.body_transform(body).unwrap().p.z, 2.0);
    assert_eq!(world.body_rotation(body).unwrap(), Default::default());

    world
        .set_body_linear_velocity(body, [1.0, 2.0, 3.0])
        .unwrap();
    assert_eq!(
        world.body_linear_velocity(body).unwrap(),
        Vec3::new(1.0, 2.0, 3.0)
    );
    assert_eq!(
        world.body_local_point_velocity(body, Vec3::ZERO).unwrap(),
        world.body_linear_velocity(body).unwrap()
    );
    assert_eq!(
        world
            .body_world_point_velocity(body, [1.0, 4.0, 2.0])
            .unwrap(),
        world.body_linear_velocity(body).unwrap()
    );
    world
        .set_body_angular_velocity(body, [0.1, 0.2, 0.3])
        .unwrap();
    assert_eq!(
        world.body_angular_velocity(body).unwrap(),
        Vec3::new(0.1, 0.2, 0.3)
    );

    world.set_body_linear_damping(body, 0.4).unwrap();
    assert_eq!(world.body_linear_damping(body).unwrap(), 0.4);
    world.set_body_angular_damping(body, 0.5).unwrap();
    assert_eq!(world.body_angular_damping(body).unwrap(), 0.5);
    world.set_body_gravity_scale(body, 0.25).unwrap();
    assert_eq!(world.body_gravity_scale(body).unwrap(), 0.25);

    world.set_body_fixed_rotation(body, true).unwrap();
    assert!(world.body_is_fixed_rotation(body).unwrap());
    world.set_body_fixed_rotation(body, false).unwrap();
    world.set_body_bullet(body, true).unwrap();
    assert!(world.body_bullet(body).unwrap());
    world.enable_body_contact_recycling(body, false).unwrap();
    assert!(!world.body_contact_recycling_enabled(body).unwrap());
    world.enable_body_hit_events(body, true).unwrap();

    assert!(world.body_mass(body).unwrap() > 0.0);
    assert!(world.body_inverse_mass(body).unwrap() > 0.0);
    let mass_data = world.body_mass_data(body).unwrap();
    world.set_body_mass_data(body, mass_data).unwrap();
    world.apply_mass_from_shapes(body).unwrap();
    let _ = world.body_local_rotational_inertia(body).unwrap();
    let _ = world.body_world_inverse_rotational_inertia(body).unwrap();
    let _ = world.body_local_center_of_mass(body).unwrap();
    let _ = world.body_world_center_of_mass(body).unwrap();
    let _ = world.body_aabb(body).unwrap();

    world
        .apply_force_to_center(body, [1.0, 0.0, 0.0], true)
        .unwrap();
    world
        .apply_force(
            body,
            [0.0, 1.0, 0.0],
            world.body_position(body).unwrap(),
            true,
        )
        .unwrap();
    world.apply_torque(body, [0.0, 0.0, 1.0], true).unwrap();
    world
        .apply_linear_impulse_to_center(body, [1.0, 0.0, 0.0], true)
        .unwrap();
    world
        .apply_linear_impulse(
            body,
            [0.0, 1.0, 0.0],
            world.body_position(body).unwrap(),
            true,
        )
        .unwrap();
    world
        .apply_angular_impulse(body, [0.0, 0.0, 0.1], true)
        .unwrap();
    world.step(1.0 / 60.0, 4).unwrap().into_result().unwrap();
    assert!(world.body_linear_velocity(body).unwrap().x > 0.0);

    let mut shapes = vec![shape];
    world.body_shapes_into(body, &mut shapes).unwrap();
    assert_eq!(shapes, vec![shape]);
    assert_eq!(world.body_shapes(body).unwrap(), vec![shape]);

    let contact_body = world.create_body(foundation.body_def()).unwrap();
    world
        .create_sphere_shape(
            contact_body,
            &foundation.shape_def(),
            &Sphere::new(Vec3::ZERO, 0.5),
        )
        .unwrap();
    let touching_body = world
        .create_body(
            foundation
                .body_def_builder()
                .body_type(BodyType::Dynamic)
                .position([0.75, 0.0, 0.0])
                .gravity_scale(0.0)
                .build(),
        )
        .unwrap();
    world
        .create_sphere_shape(
            touching_body,
            &foundation.shape_def_builder().density(1.0).build(),
            &Sphere::new(Vec3::ZERO, 0.5),
        )
        .unwrap();
    let mut contacts = Vec::new();
    for _ in 0..8 {
        world.step(1.0 / 60.0, 4).unwrap().into_result().unwrap();
        contacts = world.body_contacts(contact_body).unwrap();
        if !contacts.is_empty() {
            break;
        }
    }
    assert!(!contacts.is_empty());

    let unrelated_joint = world
        .create_joint(DistanceJointDef::new(contact_body, touching_body).length(0.75))
        .unwrap();
    let mut joints = vec![unrelated_joint];
    world.body_joints_into(body, &mut joints).unwrap();
    assert!(joints.is_empty());

    world.body_contacts_into(body, &mut contacts).unwrap();
    assert!(contacts.is_empty());
}

#[test]
fn body_runtime_respects_callback_guard() {
    let foundation = foundation();
    let mut world = foundation.create_world(foundation.world_def()).unwrap();
    let body = world.create_body(foundation.body_def()).unwrap();
    crate::support::in_callback(|| {
        assert_eq!(
            world.body_linear_velocity(body).unwrap_err(),
            boxddd::Error::InCallback
        );
    });
}

#[test]
fn world_rejects_foreign_body_and_shape_handles() {
    let foundation = foundation();
    let mut world = foundation.create_world(foundation.world_def()).unwrap();
    let local = world.create_body(foundation.body_def()).unwrap();

    let mut other = foundation.create_world(foundation.world_def()).unwrap();
    let foreign_body = other.create_body(foundation.body_def()).unwrap();
    let foreign_shape = other
        .create_sphere_shape(
            foreign_body,
            &foundation.shape_def(),
            &Sphere::new(Vec3::ZERO, 0.5),
        )
        .unwrap();

    assert_eq!(world.contains_body(foreign_body), Ok(false));
    assert_eq!(other.contains_body(foreign_body), Ok(true));
    assert_eq!(
        world.body_position(foreign_body).unwrap_err(),
        Error::ForeignHandle {
            kind: HandleKind::Body,
        }
    );
    assert_eq!(
        world
            .body_closest_point(foreign_body, Vec3::ZERO)
            .unwrap_err(),
        Error::ForeignHandle {
            kind: HandleKind::Body,
        }
    );
    assert_eq!(
        world
            .body_overlap_shape(
                foreign_body,
                Vec3::ZERO,
                &ShapeProxy::sphere(0.5).unwrap(),
                QueryFilter::default()
            )
            .unwrap_err(),
        Error::ForeignHandle {
            kind: HandleKind::Body,
        }
    );
    assert_eq!(
        world.destroy_body(foreign_body).unwrap_err(),
        Error::ForeignHandle {
            kind: HandleKind::Body,
        }
    );
    assert_eq!(other.contains_body(foreign_body), Ok(true));
    assert_eq!(
        world
            .create_sphere_shape(
                foreign_body,
                &foundation.shape_def(),
                &Sphere::new(Vec3::ZERO, 0.5)
            )
            .unwrap_err(),
        Error::ForeignHandle {
            kind: HandleKind::Body,
        }
    );
    assert_eq!(world.contains_shape(foreign_shape), Ok(false));
    assert_eq!(other.contains_shape(foreign_shape), Ok(true));
    assert_eq!(
        world.shape_body(foreign_shape).unwrap_err(),
        Error::ForeignHandle {
            kind: HandleKind::Shape,
        }
    );
    assert_eq!(
        world.destroy_shape(foreign_shape, true).unwrap_err(),
        Error::ForeignHandle {
            kind: HandleKind::Shape,
        }
    );
    assert_eq!(other.contains_shape(foreign_shape), Ok(true));

    world.destroy_body(local).unwrap();
}

#[test]
fn tuning_precision_and_buoyancy() -> boxddd::Result<()> {
    assert_eq!(
        boxddd::COMPILED_DOUBLE_PRECISION,
        boxddd::is_double_precision()
    );
    assert_eq!(boxddd::is_avx2_available(), unsafe {
        boxddd_sys::ffi::b3IsAVX2Available()
    });
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    world.enable_sse2_fallback(true)?;
    world.enable_restitution_propagation(true)?;
    assert!(world.restitution_propagation_enabled()?);
    world.set_restitution_iterations(3)?;
    assert_eq!(world.restitution_iterations()?, 3);
    assert!(world.set_restitution_iterations(-1).is_err());
    world.set_isotropic_inertia_tolerance(0.3)?;
    assert_eq!(world.isotropic_inertia_tolerance()?, 0.3);
    let body = world.create_body(
        f.body_def_builder()
            .body_type(BodyType::Dynamic)
            .fixed_rotation(true)
            .build(),
    )?;
    let shape = world.create_sphere_shape(
        body,
        &f.shape_def_builder().density(1.0).build(),
        &Sphere::new([0.0; 3], 0.5),
    )?;
    assert!(world.body(body)?.is_fixed_rotation()?);
    world.body_mut(body)?.set_safety_factor(0.25)?;
    assert_eq!(world.body(body)?.safety_factor()?, 0.25);
    world.step(0.01, 2)?.into_result()?;
    let before = world.body(body)?.linear_velocity()?.y;
    assert!(
        world
            .shape_mut(shape)?
            .apply_buoyancy([0.0; 3], [0.0; 3], 2.0, [0.0; 3], 0.0, 0.0, true)
            .is_err()
    );
    world.shape_mut(shape)?.apply_buoyancy(
        [0.0, 1.0, 0.0],
        [0.0, 2.0, 0.0],
        2.0,
        [0.0; 3],
        0.0,
        0.0,
        true,
    )?;
    world.step(0.01, 2)?.into_result()?;
    assert!(world.body(body)?.linear_velocity()?.y > before);
    assert_eq!(world.shape(shape)?.body()?, body);
    Ok(())
}

#[test]
fn last_offset_shape_removal_preserves_body_origin_and_velocity() -> boxddd::Result<()> {
    use boxddd::Pos;
    let f = foundation();
    for deferred in [false, true] {
        let mut world = f.create_world(f.world_def_builder().gravity(Vec3::ZERO).build())?;
        let body = world.create_body(f.body_def_builder().body_type(BodyType::Dynamic).build())?;
        let shape = world.create_sphere_shape(
            body,
            &f.shape_def_builder().density(1.).build(),
            &Sphere::new([2., 0., 0.], 0.5),
        )?;
        assert!(world.body_awake(body)?);
        assert_eq!(
            world.body_local_center_of_mass(body)?,
            Vec3::new(2., 0., 0.)
        );
        if deferred {
            world.set_body_angular_velocity(body, [0., 0., 3.])?;
        }
        assert_eq!(world.body_linear_velocity(body)?, Vec3::ZERO);
        let origin_velocity = world.body_local_point_velocity(body, Vec3::ZERO)?;
        assert_eq!(
            origin_velocity,
            if deferred {
                Vec3::new(0., -6., 0.)
            } else {
                Vec3::ZERO
            }
        );
        world.destroy_shape(shape, !deferred)?;
        if deferred {
            assert_eq!(world.body_linear_velocity(body)?, Vec3::ZERO);
            world.apply_mass_from_shapes(body)?;
        }
        assert_eq!(world.body_local_center_of_mass(body)?, Vec3::ZERO);
        assert_eq!(world.body_world_center_of_mass(body)?, Pos::ZERO);
        assert_eq!(world.body_position(body)?, Pos::ZERO);
        assert_eq!(world.body_linear_velocity(body)?, origin_velocity);
        assert_eq!(
            world.body_local_point_velocity(body, Vec3::ZERO)?,
            origin_velocity
        );
        if !deferred {
            world.step(1. / 60., 4)?.into_result()?;
            assert_eq!(world.body_position(body)?, Pos::ZERO);
        }
    }
    Ok(())
}

#[test]
fn mass_overrides_only_apply_to_dynamic_bodies() -> boxddd::Result<()> {
    use boxddd::{Pos, compute_sphere_mass};
    let f = foundation();
    let mass = compute_sphere_mass(&Sphere::new(Vec3::ZERO, 1.), 1.)?;
    let mut world = f.create_world(f.world_def_builder().gravity([0., -10., 0.]).build())?;
    for kind in [BodyType::Static, BodyType::Kinematic] {
        let body = world.create_body(f.body_def_builder().body_type(kind).build())?;
        assert_eq!(
            world.set_body_mass_data(body, mass),
            Err(Error::InvalidValue {
                context: "body.type",
                reason: InvalidValueReason::InvalidCombination,
            })
        );
        assert_eq!(world.body_inverse_mass(body)?, 0.);
        world.apply_linear_impulse_to_center(body, Vec3::X, true)?;
        assert_eq!(world.body_linear_velocity(body)?, Vec3::ZERO);
        world.step(1. / 60., 4)?.into_result()?;
        assert_eq!(world.body_position(body)?, Pos::ZERO);
        assert_eq!(world.body_linear_velocity(body)?, Vec3::ZERO);
    }
    let body = world.create_body(f.body_def_builder().body_type(BodyType::Dynamic).build())?;
    world.set_body_mass_data(body, mass)?;
    assert_eq!(world.body_inverse_mass(body)?, 1. / mass.mass);
    Ok(())
}

#[test]
fn body_cast_ray_extends_over_mesh_and_height_field() -> boxddd::Result<()> {
    use boxddd::{HeightField, MeshData};
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    let mesh = world.create_body(f.body_def())?;
    let field = world.create_body(f.body_def())?;
    let mesh_id = world.create_mesh_shape(
        mesh,
        &f.shape_def(),
        MeshData::grid_mesh(2, 2, 1., 1, false)?,
        [1.; 3],
    )?;
    let field_id = world.create_height_field_shape(
        field,
        &f.shape_def(),
        HeightField::builder(2, 2, vec![0.; 4]).build([1.; 3])?,
    )?;
    for (body, shape) in [(mesh, mesh_id), (field, field_id)] {
        let xf = world.body_transform(body)?;
        let cast = |y: f32| {
            world.body_cast_ray_with_options(
                body,
                [0.25, y, 0.125],
                [0., -1., 0.],
                QueryFilter::default(),
                2.,
                xf,
            )
        };
        let hit = cast(1.5)?.unwrap();
        assert_eq!(hit.shape_id, shape);
        assert!((hit.fraction - 1.5).abs() < 1e-5);
        assert!(hit.point.y.abs() < 1e-5);
        assert!(cast(2.5)?.is_none());
    }
    Ok(())
}

#[test]
fn world_cast_clips_never_widen_across_body_types() -> boxddd::Result<()> {
    use boxddd::{Pos, RayHit, ShapeCastInput};
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    let mut shapes = Vec::new();
    for (kind, x) in [
        (BodyType::Static, 5_f32),
        (BodyType::Kinematic, 3.),
        (BodyType::Dynamic, 9.),
    ] {
        let body = world.create_body(
            f.body_def_builder()
                .body_type(kind)
                .position([x, 0., 0.])
                .build(),
        )?;
        shapes.push(world.create_sphere_shape(
            body,
            &f.shape_def(),
            &Sphere::new(Vec3::ZERO, 1.),
        )?);
    }
    let delta = [10., 0., 0.];
    for (sweep, second) in [(false, 1.), (true, 1.), (false, -1.), (true, -1.)] {
        let mut visited = Vec::new();
        let visit = |hit: RayHit| {
            visited.push(hit.shape_id);
            if visited.len() == 1 { 0.4 } else { second }
        };
        if sweep {
            let input = ShapeCastInput::new(ShapeProxy::sphere(0.1)?, delta)?;
            world.visit_cast_shape(Pos::ZERO, input, QueryFilter::default(), visit)?;
        } else {
            world.visit_cast_ray(Pos::ZERO, delta, QueryFilter::default(), visit)?;
        }
        assert_eq!(visited, shapes[..2], "sweep = {sweep}, second = {second}");
    }
    assert_eq!(
        world.visit_cast_ray(Pos::ZERO, delta, QueryFilter::default(), |_| 1.1),
        Err(Error::InvalidValue {
            context: "world.cast.clip_fraction",
            reason: InvalidValueReason::OutOfRange,
        })
    );
    Ok(())
}

#[test]
fn both_step_apis_reject_unsafe_time_scales_before_advancing() -> boxddd::Result<()> {
    let spin = Vec3::new(1e20, 0., 0.);
    let motion = Vec3::new(4., 0., 0.);
    for (kind, linear, angular, dt, count, limit) in [
        (BodyType::Dynamic, Vec3::ZERO, spin, 1e-39, 1, 400.),
        (BodyType::Dynamic, Vec3::ZERO, spin, 1e-37, 100, 400.),
        // Only TAU * inv_h overflows.
        (BodyType::Dynamic, Vec3::ZERO, spin, 1.5e-38, 1, 400.),
        (BodyType::Kinematic, motion, Vec3::ZERO, 1e38, 1, 400.),
        // The displacement fits in f32 but leaves too little headroom.
        (BodyType::Kinematic, motion, Vec3::ZERO, 1e38, 1, 1.),
    ] {
        let (mut world, body) = free_sphere(kind, linear, angular)?;
        world.set_maximum_linear_speed(limit)?;
        let transform = world.body_transform(body)?;
        let bounds = world.body_aabb(body)?;
        assert!(transform.is_valid() && bounds.is_valid());
        for tasks in [false, true] {
            let result = if tasks {
                world.step_with_tasks(dt, count, |_| panic!("invalid step dispatched"))
            } else {
                world.step(dt, count)
            };
            assert_eq!(
                result.unwrap_err(),
                Error::InvalidValue {
                    context: "world.step.time_step",
                    reason: InvalidValueReason::OutOfRange,
                },
                "dt={dt}, count={count}, limit={limit}, tasks={tasks}"
            );
            assert_eq!(world.body_transform(body)?, transform);
            assert_eq!(world.body_aabb(body)?, bounds);
            assert_eq!(world.body_linear_velocity(body)?, linear);
            assert_eq!(world.body_angular_velocity(body)?, angular);
            assert!(world.body_awake(body)?);
        }
        world.step(1. / 60., 1)?.into_result()?;
        assert!(world.body_transform(body)?.is_valid());
        assert!(world.body_aabb(body)?.is_valid());
        assert!(world.body_linear_velocity(body)?.is_valid());
        assert!(world.body_angular_velocity(body)?.is_valid());
    }
    Ok(())
}

#[test]
fn both_step_apis_accept_zero_time_without_moving() -> boxddd::Result<()> {
    let (mut world, body) = free_sphere(BodyType::Dynamic, Vec3::X, Vec3::Z)?;
    let before = world.body_transform(body)?;
    world.step(0., 1)?.into_result()?;
    world.step_with_tasks(0., 1, |_| {})?.into_result()?;
    assert_eq!(world.body_transform(body)?, before);
    Ok(())
}

#[test]
fn speed_clamp_respects_the_limit_when_squared_speed_overflows() -> boxddd::Result<()> {
    let limit = Vec3::new(1e21, 0., 0.);
    let axial = Vec3::new(1e20, 0., 0.);
    let diagonal = Vec3::new(1e20, 1e20, 0.);
    for kind in [BodyType::Kinematic, BodyType::Dynamic] {
        for (initial, expected) in [
            (axial, axial),
            (diagonal, diagonal),
            (limit, limit),
            (Vec3::new(2e21, 0., 0.), limit),
        ] {
            let (mut world, body) = free_sphere(kind, initial, Vec3::ZERO)?;
            world.set_maximum_linear_speed(limit.x)?;
            world.step(1. / 60., 1)?.into_result()?;
            assert_eq!(
                world.body_linear_velocity(body)?,
                expected,
                "{kind:?} {initial:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn saturated_force_cancels_exactly_before_integration() -> boxddd::Result<()> {
    let (mut world, body) = free_sphere(BodyType::Dynamic, Vec3::ZERO, Vec3::ZERO)?;
    world.set_body_mass_data(body, unit_mass(Vec3::ZERO))?;
    for x in [2e38, 2e38, -f32::MAX] {
        world.apply_force_to_center(body, [x, 0., 0.], true)?;
    }
    world.step(1. / 60., 1)?.into_result()?;
    assert_eq!(world.body_linear_velocity(body)?, Vec3::ZERO);
    Ok(())
}

#[test]
fn saturated_torque_cancels_exactly_before_integration() -> boxddd::Result<()> {
    let (mut world, body) = free_sphere(BodyType::Dynamic, Vec3::ZERO, Vec3::ZERO)?;
    world.set_body_mass_data(body, unit_mass(Vec3::ZERO))?;
    for x in [2e38, 2e38, -f32::MAX] {
        world.apply_torque(body, [x, 0., 0.], true)?;
    }
    world.step(1. / 60., 1)?.into_result()?;
    assert_eq!(world.body_angular_velocity(body)?, Vec3::ZERO);
    Ok(())
}

#[test]
fn accumulated_forces_keep_velocity_finite_even_at_zero_dt() -> boxddd::Result<()> {
    let f = foundation();
    for dt in [1. / 60., 0.] {
        let mut world = f.create_world(f.world_def_builder().gravity(Vec3::ZERO).build())?;
        let body = world.create_body(f.body_def_builder().body_type(BodyType::Dynamic).build())?;
        world.create_sphere_shape(
            body,
            &f.shape_def_builder().density(1.).build(),
            &Sphere::new(Vec3::ZERO, 1.),
        )?;
        assert!(world.body_awake(body)?);
        for _ in 0..2 {
            world.apply_force_to_center(body, Vec3::new(2e38, 0., 0.), true)?;
        }
        world.step(dt, 1)?.into_result()?;
        let velocity = world.body_linear_velocity(body)?;
        assert!(velocity.is_valid(), "dt={dt}, velocity={velocity:?}");
        if dt == 0. {
            assert_eq!(velocity, Vec3::ZERO);
        } else {
            assert!(velocity.x > 0.);
        }
    }
    Ok(())
}

#[test]
fn gyroscopic_overflow_keeps_angular_velocity_finite() -> boxddd::Result<()> {
    let f = foundation();
    let mut world = f.create_world(f.world_def_builder().gravity(Vec3::ZERO).build())?;
    let body = world.create_body(
        f.body_def_builder()
            .body_type(BodyType::Dynamic)
            .linear_damping(0.)
            .angular_damping(0.)
            .build(),
    )?;
    world.set_body_mass_data(
        body,
        MassData {
            mass: 1.,
            center: Vec3::ZERO,
            inertia: Matrix3 {
                cx: Vec3::X,
                cy: Vec3::new(0., 2., 0.),
                cz: Vec3::new(0., 0., 2.),
            },
        },
    )?;
    world.apply_angular_impulse(body, Vec3::new(1e15, 2e15, 0.), true)?;
    assert_eq!(
        world.body_angular_velocity(body)?,
        Vec3::new(1e15, 1e15, 0.)
    );
    world.step(1. / 60., 1)?.into_result()?;
    assert!(world.body_angular_velocity(body)?.is_valid());
    Ok(())
}

#[test]
fn target_transform_rejects_overflow_before_changing_velocity() -> boxddd::Result<()> {
    use boxddd::{Pos, Quat, WorldTransform};
    let f = foundation();
    let mut world = f.create_world(f.world_def_builder().gravity(Vec3::ZERO).build())?;
    let body = world.create_body(f.body_def_builder().body_type(BodyType::Dynamic).build())?;
    assert!(world.body_awake(body)?);
    let target = WorldTransform::new(Pos::new(8., 0., 0.), Quat::IDENTITY);
    for (xf, dt) in [
        (target, f32::MIN_POSITIVE),
        (target, 1e-20), // The components fit, but the squared speed overflows.
        (WorldTransform::IDENTITY, f32::from_bits(1)),
        (
            WorldTransform::new(Pos::ZERO, Quat::new(Vec3::X, 0.)),
            5e-39,
        ),
    ] {
        assert_eq!(
            world.set_body_target_transform(body, xf, dt, true),
            Err(Error::InvalidValue {
                context: "body.target_transform",
                reason: InvalidValueReason::OutOfRange,
            })
        );
        assert_eq!(world.body_linear_velocity(body)?, Vec3::ZERO);
        assert_eq!(world.body_angular_velocity(body)?, Vec3::ZERO);
    }
    world.step(1. / 60., 1)?.into_result()?;

    // Rotation alone can move an offset center even when the origin stays put.
    world.create_sphere_shape(
        body,
        &f.shape_def_builder().density(1.).build(),
        &Sphere::new(Vec3::X, 1.),
    )?;
    let turn = WorldTransform::new(Pos::ZERO, Quat::new(Vec3::Z, 0.));
    assert!(matches!(
        world.set_body_target_transform(body, turn, 1e-20, true),
        Err(Error::InvalidValue { .. })
    ));
    assert_eq!(world.body_linear_velocity(body)?, Vec3::ZERO);
    world.set_body_target_transform(body, turn, 0.5, true)?;
    assert_eq!(world.body_linear_velocity(body)?, Vec3::new(-4., 0., 0.));
    assert_eq!(world.body_angular_velocity(body)?, Vec3::new(0., 0., 4.));
    Ok(())
}

#[test]
fn stationary_body_rejects_a_mass_center_that_cannot_rotate_safely() -> boxddd::Result<()> {
    let (mut world, body) = free_sphere(BodyType::Dynamic, Vec3::ZERO, Vec3::ZERO)?;
    let before = world.body_mass_data(body)?;
    assert_eq!(
        world.set_body_mass_data(body, unit_mass(Vec3::new(2e38, 0., 0.))),
        Err(Error::InvalidValue {
            context: "body.mass_center",
            reason: InvalidValueReason::OutOfRange,
        })
    );
    assert_eq!(world.body_mass_data(body)?, before);
    Ok(())
}

#[cfg(not(feature = "double-precision"))]
#[test]
fn transform_rejects_overflow_of_the_center_or_a_future_origin() -> boxddd::Result<()> {
    use boxddd::{Pos, Quat};
    let (mut world, body) = free_sphere(BodyType::Dynamic, Vec3::ZERO, Vec3::ZERO)?;
    world.set_body_mass_data(body, unit_mass(Vec3::new(1e37, 0., 0.)))?;
    let before = world.body_transform(body)?;
    for (x, rotation) in [
        (3.35e38, Quat::IDENTITY),
        // The center fits, but a half turn would put the origin out of range.
        (3.25e38, Quat::IDENTITY),
        (-3.25e38, Quat::new(Vec3::Z, 0.)),
    ] {
        assert_eq!(
            world.set_body_transform(body, Pos::new(x, 0., 0.), rotation),
            Err(Error::InvalidValue {
                context: "body.transform",
                reason: InvalidValueReason::OutOfRange,
            })
        );
        assert_eq!(world.body_transform(body)?, before);
    }
    Ok(())
}

#[test]
fn rotating_about_a_large_mass_offset_keeps_the_body_finite() -> boxddd::Result<()> {
    for offset in [1e6, 1e36] {
        let (mut world, body) = free_sphere(BodyType::Dynamic, Vec3::ZERO, Vec3::ZERO)?;
        world.set_body_mass_data(body, unit_mass(Vec3::new(offset, 0., 0.)))?;
        world.set_body_angular_velocity(body, Vec3::Z)?;
        let initial = world.body_transform(body)?;
        for _ in 0..10 {
            world.step(0.5, 1)?.into_result()?;
            assert!(world.body_transform(body)?.is_valid());
            assert!(world.body_world_center_of_mass(body)?.is_valid());
            assert!(world.body_linear_velocity(body)?.is_valid());
            assert!(world.body_angular_velocity(body)?.is_valid());
            assert!(world.body_aabb(body)?.is_valid());
        }
        assert_ne!(world.body_position(body)?, initial.p);
        assert_ne!(world.body_rotation(body)?, initial.q);
    }
    Ok(())
}

#[test]
fn mass_center_shift_rejects_velocity_overflow_before_mutation() -> boxddd::Result<()> {
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    let body = world.create_body(
        f.body_def_builder()
            .body_type(BodyType::Dynamic)
            .angular_velocity([0., 0., 20.])
            .build(),
    )?;
    assert!(world.body_awake(body)?);
    let before = world.body_mass_data(body)?;
    // The offset fits the rotation budget, but omega cross offset overflows.
    let mass = unit_mass(Vec3::new(2e37, 0., 0.));
    let expected = Error::InvalidValue {
        context: "body.mass_center",
        reason: InvalidValueReason::OutOfRange,
    };
    assert_eq!(world.set_body_mass_data(body, mass).unwrap_err(), expected);
    assert_eq!(world.body_mass_data(body)?, before);
    assert_eq!(world.body_linear_velocity(body)?, Vec3::ZERO);

    // Attaching an offset shape recomputes the same velocity shift from its mass.
    world.set_body_angular_velocity(body, [0., 0., 2e38])?;
    let attach = world.create_sphere_shape(
        body,
        &f.shape_def_builder().density(1.).build(),
        &Sphere::new([2., 0., 0.], 1.),
    );
    assert_eq!(attach.unwrap_err(), expected);
    assert!(world.body_shapes(body)?.is_empty());
    assert_eq!(world.body_mass_data(body)?, before);
    assert_eq!(world.body_linear_velocity(body)?, Vec3::ZERO);

    // The cross product fits here, but adding it to the initial velocity does not.
    let velocity = Vec3::new(0., 2e38, 0.);
    world.set_body_linear_velocity(body, velocity)?;
    let offset = unit_mass(Vec3::X);
    assert_eq!(
        world.set_body_mass_data(body, offset).unwrap_err(),
        expected
    );
    assert_eq!(world.body_linear_velocity(body)?, velocity);
    assert_eq!(world.body_mass_data(body)?, before);
    Ok(())
}

#[cfg(not(feature = "double-precision"))]
#[test]
fn extreme_world_coordinate_advance_clamps_instead_of_overflowing_broadphase() -> boxddd::Result<()>
{
    use boxddd::Pos;
    for tasks in [false, true] {
        let f = foundation();
        let mut world = f.create_world(
            f.world_def_builder()
                .gravity(Vec3::ZERO)
                .maximum_linear_speed(2e37)
                .build(),
        )?;
        let body = world.create_body(
            f.body_def_builder()
                .body_type(BodyType::Kinematic)
                .position(Pos::new(3.3e38, 0., 0.))
                .linear_velocity([2e37, 0., 0.])
                .linear_damping(0.)
                .build(),
        )?;
        world.create_sphere_shape(body, &f.shape_def(), &Sphere::new(Vec3::ZERO, 1.))?;
        if tasks {
            world
                .step_with_tasks(1.0, 1, |batch| {
                    for task in batch {
                        task.run();
                    }
                })?
                .into_result()?;
        } else {
            world.step(1.0, 1)?.into_result()?;
        }
        assert!(world.body_transform(body)?.is_valid());
        assert!(world.body_aabb(body)?.is_valid());
        assert!(world.body_linear_velocity(body)?.is_valid());
    }
    Ok(())
}

#[cfg(feature = "double-precision")]
#[test]
fn double_precision_bullet_proxy_span_overflow_is_clamped_before_tree_update() -> boxddd::Result<()>
{
    use boxddd::Pos;
    let speed = 2.0_f32.powi(54);
    for tasks in [false, true] {
        let f = foundation();
        let mut world = f.create_world(
            f.world_def_builder()
                .gravity(Vec3::ZERO)
                .maximum_linear_speed(speed)
                .build(),
        )?;
        let body = world.create_body(
            f.body_def_builder()
                .body_type(BodyType::Dynamic)
                .position(Pos::new(4.0, 0.0, 0.0))
                .linear_velocity([speed, 0., 0.])
                .linear_damping(0.)
                .bullet(true)
                .build(),
        )?;
        let shape = world.create_sphere_shape(
            body,
            &f.shape_def_builder().density(1.).build(),
            &Sphere::new(Vec3::ZERO, 1.),
        )?;
        if tasks {
            world
                .step_with_tasks(1.0, 1, |batch| {
                    for task in batch {
                        task.run();
                    }
                })?
                .into_result()?;
        } else {
            world.step(1.0, 1)?.into_result()?;
        }
        assert!(world.body_transform(body)?.is_valid());
        assert_eq!(world.body_position(body)?, Pos::new(4.0, 0.0, 0.0));
        assert_eq!(world.body_linear_velocity(body)?, Vec3::ZERO);
        let aabb = world.shape_aabb(shape)?;
        assert!(aabb.is_valid());
        let span = aabb.upper_bound.x - aabb.lower_bound.x;
        let huge = boxddd_sys::native_abi().huge(f.config().length_units_per_meter);
        assert!(span.is_finite() && span < huge, "span={span}, huge={huge}");
    }
    Ok(())
}

#[test]
fn extreme_motor_joint_spring_frequencies_remain_finite_through_relaxation() -> boxddd::Result<()> {
    use boxddd::{MotorJointDef, Pos, Quat};
    let f = foundation();
    let mut world = f.create_world(f.world_def_builder().gravity(Vec3::ZERO).build())?;
    let anchor = world.create_body(f.body_def())?;
    let body = world.create_body(
        f.body_def_builder()
            .body_type(BodyType::Dynamic)
            .position(Pos::new(0., 1., 0.))
            .rotation(Quat::new(Vec3::new(0., 0., 0.5_f32.sqrt()), 0.5_f32.sqrt()))
            .build(),
    )?;
    world.create_sphere_shape(
        body,
        &f.shape_def_builder().density(1.).build(),
        &Sphere::new(Vec3::ZERO, 1.),
    )?;
    let joint = world.create_joint(
        MotorJointDef::new(anchor, body)
            .angular_spring(1e22, 1.0, 1.0)
            .linear_spring(1e22, 1.0, 1.0),
    )?;
    for _ in 0..3 {
        world.step(1. / 60., 1)?.into_result()?;
        assert!(world.body_linear_velocity(body)?.is_valid());
        assert!(world.body_angular_velocity(body)?.is_valid());
        assert!(world.body_transform(body)?.is_valid());
        assert!(world.joint_constraint_force(joint)?.is_valid());
        assert!(world.joint_constraint_torque(joint)?.is_valid());
    }
    assert!(world.body_linear_velocity(body)?.y < 0.0);
    world.set_motor_joint_angular_hertz(joint, f32::MAX)?;
    world.set_motor_joint_linear_hertz(joint, f32::MAX)?;
    world.step(1. / 60., 1)?.into_result()?;
    assert!(world.body_linear_velocity(body)?.is_valid());
    assert!(world.body_angular_velocity(body)?.is_valid());
    assert!(world.joint_constraint_force(joint)?.is_valid());
    assert!(world.joint_constraint_torque(joint)?.is_valid());
    Ok(())
}

#[test]
fn speed_clamp_handles_tiny_limits_and_underflowing_squared_speeds() -> boxddd::Result<()> {
    for (initial, limit) in [
        (Vec3::new(1e38, 0., 0.), 1e-7_f32),
        (Vec3::new(1e38, 0., 0.), 1e-8_f32),
        (Vec3::new(1e-24, 0., 0.), 1e-30_f32),
    ] {
        let (mut world, body) = free_sphere(BodyType::Kinematic, initial, Vec3::ZERO)?;
        world.set_maximum_linear_speed(limit)?;
        world.step(1. / 60., 1)?.into_result()?;
        let v = world.body_linear_velocity(body)?;
        assert!(v.is_valid(), "initial={initial:?}, limit={limit}, v={v:?}");
        assert!(
            (v.x - limit).abs() <= limit * 1e-5,
            "initial={initial:?}, limit={limit}, v={v:?}"
        );
        assert_eq!((v.y, v.z), (0., 0.));
    }
    Ok(())
}

#[test]
fn fast_rotation_large_angle_delta_preserves_rotated_orientation() -> boxddd::Result<()> {
    use boxddd::Quat;
    let f = foundation();
    let mut world = f.create_world(f.world_def_builder().gravity(Vec3::ZERO).build())?;
    let body = world.create_body(
        f.body_def_builder()
            .body_type(BodyType::Kinematic)
            .rotation(Quat::new(Vec3::Z, 0.))
            .angular_velocity([1e20, 0., 0.])
            .angular_damping(0.)
            .allow_fast_rotation(true)
            .build(),
    )?;
    world.step(1.0, 1)?.into_result()?;
    let q = world.body_rotation(body)?;
    assert!(q.is_valid());
    // Integrating a huge X spin onto a half turn about Z yields a half turn about Y,
    // never silently resetting to identity via f32 quaternion lengthSq overflow.
    assert!(q.s.abs() < 1e-4, "unexpected reset to identity: {q:?}");
    assert!(
        (q.v.y.abs() - 1.0).abs() < 1e-4,
        "unexpected orientation: {q:?}"
    );
    Ok(())
}

#[test]
fn prismatic_spring_with_f32_max_target_keeps_velocities_finite() -> boxddd::Result<()> {
    use boxddd::PrismaticJointDef;
    let f = foundation();
    let mut world = f.create_world(f.world_def_builder().gravity(Vec3::ZERO).build())?;
    let a = world.create_body(f.body_def_builder().body_type(BodyType::Dynamic).build())?;
    let b = world.create_body(f.body_def_builder().body_type(BodyType::Dynamic).build())?;
    for body in [a, b] {
        world.create_sphere_shape(
            body,
            &f.shape_def_builder().density(1.).build(),
            &Sphere::new(Vec3::ZERO, 1.),
        )?;
    }
    let joint = world.create_joint(
        PrismaticJointDef::new(a, b)
            .spring(true, 10.0, 0.0)
            .target_translation(f32::MAX),
    )?;
    world.step(1. / 60., 4)?.into_result()?;
    for body in [a, b] {
        assert!(world.body_linear_velocity(body)?.is_valid());
        assert!(world.body_angular_velocity(body)?.is_valid());
        assert!(world.body_transform(body)?.is_valid());
    }
    assert!(world.joint_constraint_force(joint)?.is_valid());
    Ok(())
}

#[test]
fn motor_joint_extreme_dt_and_hertz_keeps_cached_impulse_finite() -> boxddd::Result<()> {
    use boxddd::{MotorJointDef, Quat, Transform};
    let f = foundation();
    let mut world = f.create_world(f.world_def_builder().gravity(Vec3::ZERO).build())?;
    let a = world.create_body(f.body_def())?;
    let b = world.create_body(f.body_def_builder().body_type(BodyType::Dynamic).build())?;
    world.set_body_mass_data(b, unit_mass(Vec3::ZERO))?;
    let dt = 2.0_f32.powi(-124);
    let hertz = 2.0_f32.powi(124);
    let joint = world.create_joint(
        MotorJointDef::new(a, b)
            .local_frame_a(Transform::new(Vec3::new(32.0, 0.0, 0.0), Quat::IDENTITY))
            .linear_spring(hertz, 0.0, 1.0),
    )?;
    world.step(dt, 1)?.into_result()?;
    assert!(world.body_linear_velocity(b)?.is_valid());
    let force = world.joint_constraint_force(joint)?;
    assert!(force.is_valid(), "force={force:?}");
    assert!((force.x - 1.0).abs() < 1e-4, "force={force:?}");
    Ok(())
}

#[test]
fn ccd_timeloss_gravity_compensation_stays_finite_and_capped() -> boxddd::Result<()> {
    use boxddd::Pos;
    let f = foundation();
    let mut world = f.create_world(
        f.world_def_builder()
            .gravity([4.0, 0.0, 0.0])
            .maximum_linear_speed(8.0)
            .build(),
    )?;
    let wall = world.create_body(
        f.body_def_builder()
            .position(Pos::new(6.0, 0.0, 0.0))
            .build(),
    )?;
    world.create_sphere_shape(wall, &f.shape_def(), &Sphere::new(Vec3::ZERO, 1.0))?;
    let ball = world.create_body(
        f.body_def_builder()
            .body_type(BodyType::Dynamic)
            .gravity_scale(f32::MAX)
            .linear_damping(0.0)
            .build(),
    )?;
    world.create_sphere_shape(
        ball,
        &f.shape_def_builder().density(1.0).build(),
        &Sphere::new(Vec3::ZERO, 1.0),
    )?;
    world.step(1.0, 1)?.into_result()?;
    let v = world.body_linear_velocity(ball)?;
    assert!(v.is_valid(), "v={v:?}");
    assert!(v.x.abs() <= 8.0 + 1e-4, "v={v:?}");
    Ok(())
}

#[test]
fn ccd_no_hit_long_sweep_keeps_world_space_shape_aabb_covering_sphere() -> boxddd::Result<()> {
    use boxddd::{Aabb, Pos, QueryFilter};
    let speed = 2.0_f32.powi(26);
    let f = foundation();
    let mut world = f.create_world(
        f.world_def_builder()
            .gravity(Vec3::ZERO)
            .maximum_linear_speed(speed)
            .build(),
    )?;
    let ball = world.create_body(
        f.body_def_builder()
            .body_type(BodyType::Dynamic)
            .position(Pos::from(Vec3::new(-speed, 0.0, 0.0)))
            .linear_velocity([speed, 0.0, 0.0])
            .linear_damping(0.0)
            .build(),
    )?;
    let shape = world.create_sphere_shape(
        ball,
        &f.shape_def_builder().density(1.0).build(),
        &Sphere::new(Vec3::ZERO, 1.0),
    )?;
    world.step(1.0, 1)?.into_result()?;
    let aabb = world.shape_aabb(shape)?;
    assert!(
        aabb.lower_bound.x <= -1.0 && aabb.upper_bound.x >= 1.0,
        "aabb={aabb:?}"
    );
    let query = Aabb {
        lower_bound: Vec3::new(0.45, -0.05, -0.05),
        upper_bound: Vec3::new(0.55, 0.05, 0.05),
    };
    let hits = world.overlap_aabb(query, QueryFilter::default())?;
    assert!(
        hits.iter().any(|hit| hit.shape_id == shape),
        "expected sphere hit near x=0.5, aabb={aabb:?}, hits={hits:?}"
    );
    Ok(())
}

#[test]
fn bullet_ccd_toi_rollback_synchronizes_world_inverse_inertia() -> boxddd::Result<()> {
    use boxddd::{MassData, Matrix3, Pos};
    let f = foundation();
    let mut world = f.create_world(f.world_def_builder().gravity(Vec3::ZERO).build())?;
    let wall = world.create_body(
        f.body_def_builder()
            .position(Pos::new(6.0, 0.0, 0.0))
            .build(),
    )?;
    world.create_sphere_shape(wall, &f.shape_def(), &Sphere::new(Vec3::ZERO, 1.0))?;
    let bullet = world.create_body(
        f.body_def_builder()
            .body_type(BodyType::Dynamic)
            .bullet(true)
            .linear_velocity([8.0, 0.0, 0.0])
            .angular_velocity([0.0, 0.0, 0.5])
            .linear_damping(0.0)
            .angular_damping(0.0)
            .build(),
    )?;
    world.create_sphere_shape(
        bullet,
        &f.shape_def_builder().density(1.0).build(),
        &Sphere::new(Vec3::ZERO, 1.0),
    )?;
    world.set_body_mass_data(
        bullet,
        MassData {
            mass: 1.0,
            center: Vec3::ZERO,
            inertia: Matrix3 {
                cx: Vec3::new(1.0, 0.0, 0.0),
                cy: Vec3::new(0.0, 2.0, 0.0),
                cz: Vec3::new(0.0, 0.0, 2.0),
            },
        },
    )?;
    world.step(1.0, 1)?.into_result()?;
    let q = world.body_rotation(bullet)?;
    let inv = world.body_world_inverse_rotational_inertia(bullet)?;
    let r00 = 1.0 - 2.0 * (q.v.y * q.v.y + q.v.z * q.v.z);
    let r01 = 2.0 * (q.v.x * q.v.y - q.v.z * q.s);
    let r02 = 2.0 * (q.v.x * q.v.z + q.v.y * q.s);
    let expected_xx = r00 * r00 * 1.0 + r01 * r01 * 0.5 + r02 * r02 * 0.5;
    assert!(
        (inv.cx.x - expected_xx).abs() < 1e-4,
        "inv.cx.x={} expected={} q={q:?}",
        inv.cx.x,
        expected_xx
    );
    Ok(())
}

#[test]
fn instant_linear_impulses_use_overflow_and_underflow_safe_speed_clamp() -> boxddd::Result<()> {
    for (impulse, limit) in [(1e-24_f32, 1e-30_f32), (1e-18_f32, 2e-19_f32)] {
        let (mut world, body) = free_sphere(BodyType::Dynamic, Vec3::ZERO, Vec3::ZERO)?;
        world.set_body_mass_data(body, unit_mass(Vec3::ZERO))?;
        world.set_maximum_linear_speed(limit)?;
        world.apply_linear_impulse_to_center(body, [impulse, 0.0, 0.0], true)?;
        let v = world.body_linear_velocity(body)?;
        assert!(
            (v.x - limit).abs() <= limit * 1e-5,
            "impulse={impulse}, limit={limit}, v={v:?}"
        );
    }
    Ok(())
}

#[test]
fn mesh_sensor_ccd_distinguishes_hits_from_misses_outside_triangle() -> boxddd::Result<()> {
    use boxddd::{MeshData, MeshDataOptions, Pos};
    let f = foundation();
    for (x, y, expected_begins) in [(9.0, 9.0, 0usize), (2.0, 2.0, 1usize)] {
        let mut world = f.create_world(f.world_def_builder().gravity(Vec3::ZERO).build())?;
        let mesh = MeshData::from_triangles(
            [
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(10.0, 0.0, 0.0),
                Vec3::new(0.0, 10.0, 0.0),
            ],
            [0, 1, 2],
            None,
            MeshDataOptions::default(),
        )?;
        let sensor_body = world.create_body(f.body_def())?;
        world.create_mesh_shape(
            sensor_body,
            &f.shape_def_builder()
                .sensor(true)
                .enable_sensor_events(true)
                .build(),
            mesh,
            [1.0; 3],
        )?;
        let ball = world.create_body(
            f.body_def_builder()
                .body_type(BodyType::Dynamic)
                .position(Pos::new(x, y, 5.0))
                .linear_velocity([0.0, 0.0, -10.0])
                .linear_damping(0.0)
                .build(),
        )?;
        world.create_sphere_shape(
            ball,
            &f.shape_def_builder()
                .density(1.0)
                .enable_sensor_events(true)
                .build(),
            &Sphere::new(Vec3::ZERO, 0.25),
        )?;
        world.step(1.0, 1)?.into_result()?;
        let mut begins = 0;
        world.with_sensor_events_view(|begin, _| {
            begins = begin.count();
        })?;
        assert_eq!(begins, expected_begins, "ball at ({x}, {y})");
    }
    Ok(())
}

#[test]
fn sensor_positive_group_index_overrides_zero_mask_in_discrete_and_ccd() -> boxddd::Result<()> {
    use boxddd::{Filter, Pos};
    let f = foundation();
    for (sensor_group, visitor_group, expected) in
        [(7, 7, 1usize), (-7, -7, 0usize), (7, 8, 0usize)]
    {
        for (sensor_category, visitor_category) in [(1, 1), (1, 0), (0, 1), (0, 0)] {
            for ccd in [false, true] {
                let mut world =
                    f.create_world(f.world_def_builder().gravity(Vec3::ZERO).build())?;
                let sensor_body = world.create_body(f.body_def())?;
                let sensor_filter = Filter {
                    category_bits: sensor_category,
                    mask_bits: 0,
                    group_index: sensor_group,
                };
                world.create_sphere_shape(
                    sensor_body,
                    &f.shape_def_builder()
                        .sensor(true)
                        .enable_sensor_events(true)
                        .filter(sensor_filter)
                        .build(),
                    &Sphere::new(Vec3::ZERO, 1.0),
                )?;
                let visitor_filter = Filter {
                    category_bits: visitor_category,
                    mask_bits: 0,
                    group_index: visitor_group,
                };
                let visitor_body = world.create_body(
                    f.body_def_builder()
                        .body_type(BodyType::Dynamic)
                        .position(if ccd {
                            Pos::new(-5.0, 0.0, 0.0)
                        } else {
                            Pos::ZERO
                        })
                        .linear_velocity(if ccd {
                            [10.0, 0.0, 0.0]
                        } else {
                            [0.0, 0.0, 0.0]
                        })
                        .linear_damping(0.0)
                        .build(),
                )?;
                world.create_sphere_shape(
                    visitor_body,
                    &f.shape_def_builder()
                        .density(1.0)
                        .enable_sensor_events(true)
                        .filter(visitor_filter)
                        .build(),
                    &Sphere::new(Vec3::ZERO, 0.25),
                )?;
                world.step(1.0, 1)?.into_result()?;
                let mut begins = 0;
                world.with_sensor_events_view(|begin, _| begins = begin.count())?;
                assert_eq!(
                    begins, expected,
                    "sensor_group={sensor_group}, visitor_group={visitor_group}, sensor_category={sensor_category}, visitor_category={visitor_category}, ccd={ccd}"
                );
            }
        }
    }
    Ok(())
}

#[cfg(feature = "double-precision")]
#[test]
fn double_precision_ccd_toi_rejects_unrepresentable_midpoint_proxy_atomically() -> boxddd::Result<()>
{
    use boxddd::Pos;
    let h = 2.0_f64.powi(52) + 2.0_f64.powi(30);
    let f = foundation();
    let mut world = f.create_world(f.world_def_builder().gravity(Vec3::ZERO).build())?;
    let wall = world.create_body(
        f.body_def_builder()
            .position(Pos::new(h + 2.0, 1.5, 0.0))
            .build(),
    )?;
    world.create_sphere_shape(wall, &f.shape_def(), &Sphere::new(Vec3::ZERO, 1.5))?;
    let ball = world.create_body(
        f.body_def_builder()
            .body_type(BodyType::Dynamic)
            .position(Pos::new(h - 4.0, -3.0, 0.0))
            .linear_velocity([8.0, 6.0, 0.0])
            .linear_damping(0.0)
            .build(),
    )?;
    let shape = world.create_sphere_shape(
        ball,
        &f.shape_def_builder().density(1.0).build(),
        &Sphere::new(Vec3::ZERO, 1.0),
    )?;
    world.step(1.0, 1)?.into_result()?;
    let pos = world.body_position(ball)?;
    let aabb = world.shape_aabb(shape)?;
    assert!(aabb.is_valid());
    let span = aabb.upper_bound.x - aabb.lower_bound.x;
    let huge = boxddd_sys::native_abi().huge(f.config().length_units_per_meter);
    assert!(span.is_finite() && span < huge, "span={span}, huge={huge}");
    assert!(
        f64::from(aabb.lower_bound.y) <= pos.y && pos.y <= f64::from(aabb.upper_bound.y),
        "body pose {pos:?} diverged from shape AABB {aabb:?}"
    );
    Ok(())
}
