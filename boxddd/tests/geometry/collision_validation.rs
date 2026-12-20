use boxddd::error::InvalidValueReason;
use boxddd::{
    Capsule, CollisionPlane, DistanceInput, Error, Foundation, HeightField, Hull, MeshData, Plane,
    Quat, ShapeCastInput, ShapeCastPairInput, ShapeProxy, Sphere, Sweep, TimeOfImpactInput,
    Transform, Vec3, collide_triangle_and_sphere, compute_capsule_mass, compute_height_field_aabb,
    compute_hull_aabb, compute_mesh_aabb, compute_sphere_aabb, compute_sphere_mass,
    shape_cast_pair, shape_cast_sphere, shape_distance, solve_planes, sweep_transform,
    time_of_impact,
};

#[test]
fn shape_proxy_validates_owned_point_cloud() {
    assert_eq!(
        ShapeProxy::new(Vec::<Vec3>::new(), 0.0).unwrap_err(),
        Error::InvalidValue {
            context: "shape_proxy.points",
            reason: InvalidValueReason::OutOfRange,
        }
    );
    assert_eq!(
        ShapeProxy::new(vec![Vec3::ZERO], f32::NAN).unwrap_err(),
        Error::InvalidValue {
            context: "shape_proxy.radius",
            reason: InvalidValueReason::NonFinite,
        }
    );
    assert_eq!(
        ShapeProxy::new(vec![Vec3::new(f32::INFINITY, 0.0, 0.0)], 0.0).unwrap_err(),
        Error::InvalidValue {
            context: "shape_proxy.points",
            reason: InvalidValueReason::NonFinite,
        }
    );

    let proxy = ShapeProxy::capsule(Vec3::ZERO, Vec3::X, 0.25).unwrap();
    assert_eq!(proxy.points().len(), 2);
    assert_eq!(proxy.radius(), 0.25);
}

#[test]
fn mass_and_aabb_helpers_validate_inputs() {
    Foundation::initialize_default().unwrap();
    let sphere = Sphere::new(Vec3::ZERO, 1.0);
    assert!(compute_sphere_mass(&sphere, 1.0).unwrap().mass > 0.0);
    assert_eq!(
        compute_sphere_mass(&sphere, -1.0).unwrap_err(),
        Error::InvalidValue {
            context: "compute_sphere_mass.density",
            reason: InvalidValueReason::OutOfRange,
        }
    );

    let capsule = Capsule::new(Vec3::ZERO, Vec3::Y, 0.25);
    assert!(compute_capsule_mass(&capsule, 2.0).unwrap().mass > 0.0);
    let sphere_aabb = compute_sphere_aabb(&sphere, Transform::IDENTITY).unwrap();
    assert!(sphere_aabb.lower_bound.x < sphere_aabb.upper_bound.x);

    let hull = Hull::rock(0.5).unwrap();
    let hull_aabb = compute_hull_aabb(&hull, Transform::IDENTITY).unwrap();
    assert!(hull_aabb.lower_bound.x <= hull_aabb.upper_bound.x);

    let mesh = MeshData::box_mesh(Vec3::ZERO, [1.0, 1.0, 1.0], true).unwrap();
    let mesh_aabb = compute_mesh_aabb(&mesh, Transform::IDENTITY, [1.0, 1.0, 1.0]).unwrap();
    assert!(mesh_aabb.lower_bound.y <= mesh_aabb.upper_bound.y);

    let height = HeightField::grid(4, 4, [1.0, 1.0, 1.0], false).unwrap();
    let height_aabb = compute_height_field_aabb(&height, Transform::IDENTITY).unwrap();
    assert!(height_aabb.lower_bound.z <= height_aabb.upper_bound.z);
}

#[test]
fn advanced_collision_helpers_validate_inputs() {
    Foundation::initialize_default().unwrap();
    let sphere = ShapeProxy::sphere(1.0).unwrap();
    let invalid_transform = Transform::new(Vec3::ZERO, Quat::new(Vec3::ZERO, f32::NAN));
    assert_eq!(
        DistanceInput::new(sphere.clone(), sphere.clone(), invalid_transform).unwrap_err(),
        Error::InvalidValue {
            context: "transform",
            reason: InvalidValueReason::NonFinite,
        }
    );
    assert_eq!(
        shape_distance(
            DistanceInput::new(sphere.clone(), sphere.clone(), Transform::IDENTITY).unwrap()
        )
        .unwrap()
        .distance,
        0.0
    );
    assert_eq!(
        ShapeCastPairInput::with_options(
            sphere.clone(),
            sphere.clone(),
            Transform::IDENTITY,
            [f32::NAN, 0.0, 0.0],
            1.0,
            false,
        )
        .unwrap_err(),
        Error::InvalidValue {
            context: "shape_cast_pair.translation_b",
            reason: InvalidValueReason::NonFinite,
        }
    );
    assert!(
        shape_cast_pair(
            ShapeCastPairInput::new(sphere.clone(), sphere.clone(), Transform::IDENTITY, Vec3::X)
                .unwrap(),
        )
        .is_ok()
    );
    let mut mutated_shape_cast = ShapeCastInput::new(sphere.clone(), [1.0, 0.0, 0.0]).unwrap();
    mutated_shape_cast.max_fraction = f32::NAN;
    assert_eq!(
        shape_cast_sphere(&Sphere::new(Vec3::ZERO, 0.5), mutated_shape_cast).unwrap_err(),
        Error::InvalidValue {
            context: "shape_cast.max_fraction",
            reason: InvalidValueReason::NonFinite,
        }
    );

    assert_eq!(
        Sweep::new(
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::ZERO,
            Quat::new(Vec3::ZERO, f32::NAN),
            Quat::IDENTITY,
        )
        .unwrap_err(),
        Error::InvalidValue {
            context: "sweep.q1",
            reason: InvalidValueReason::NonFinite,
        }
    );
    let invalid_sweep = Sweep {
        local_center: Vec3::ZERO,
        c1: Vec3::ZERO,
        c2: Vec3::ZERO,
        q1: Quat::new(Vec3::ZERO, f32::NAN),
        q2: Quat::IDENTITY,
    };
    assert_eq!(
        sweep_transform(invalid_sweep, 0.0).unwrap_err(),
        Error::InvalidValue {
            context: "sweep.q1",
            reason: InvalidValueReason::NonFinite,
        }
    );
    assert_eq!(
        sweep_transform(
            Sweep::new(
                Vec3::ZERO,
                Vec3::ZERO,
                Vec3::ZERO,
                Quat::IDENTITY,
                Quat::IDENTITY,
            )
            .unwrap(),
            f32::NAN,
        )
        .unwrap_err(),
        Error::InvalidValue {
            context: "sweep_transform.time",
            reason: InvalidValueReason::NonFinite,
        }
    );
    assert_eq!(
        TimeOfImpactInput::with_max_fraction(
            sphere.clone(),
            sphere,
            Sweep::default(),
            Sweep::default(),
            f32::NAN,
        )
        .unwrap_err(),
        Error::InvalidValue {
            context: "time_of_impact.max_fraction",
            reason: InvalidValueReason::NonFinite,
        }
    );
    assert!(
        time_of_impact(
            TimeOfImpactInput::new(
                ShapeProxy::sphere(1.0).unwrap(),
                ShapeProxy::sphere(1.0).unwrap(),
                Sweep::default(),
                Sweep::default(),
            )
            .unwrap()
        )
        .is_ok()
    );

    assert_eq!(
        CollisionPlane::new(
            Plane {
                normal: Vec3::new(f32::NAN, 0.0, 0.0),
                offset: 0.0,
            },
            1.0,
            true,
        )
        .unwrap_err(),
        Error::InvalidValue {
            context: "collision_plane.normal",
            reason: InvalidValueReason::NonFinite,
        }
    );
    assert_eq!(
        CollisionPlane::new(
            Plane {
                normal: Vec3::new(2.0, 0.0, 0.0),
                offset: 0.0,
            },
            1.0,
            true,
        )
        .unwrap_err(),
        Error::InvalidValue {
            context: "collision_plane.normal",
            reason: InvalidValueReason::Malformed,
        }
    );
    let mut empty_planes = [];
    assert_eq!(
        solve_planes(Vec3::ZERO, &mut empty_planes).unwrap_err(),
        Error::InvalidValue {
            context: "solve_planes.planes",
            reason: InvalidValueReason::OutOfRange,
        }
    );
    assert_eq!(
        collide_triangle_and_sphere(
            [Vec3::ZERO, Vec3::X, Vec3::new(2.0, 0.0, 0.0)],
            &Sphere::new(Vec3::ZERO, 1.0),
        )
        .unwrap_err(),
        Error::InvalidValue {
            context: "collide_triangle_and_sphere.triangle_a",
            reason: InvalidValueReason::InvalidCombination,
        }
    );
}

#[test]
fn ray_casts_require_fraction_strictly_below_native_limit() -> boxddd::Result<()> {
    use boxddd::{
        Compound, DynamicTree, RayCastInput, ray_cast_capsule, ray_cast_compound,
        ray_cast_height_field, ray_cast_hollow_sphere, ray_cast_hull, ray_cast_mesh,
        ray_cast_sphere,
    };
    let units = Foundation::initialize_default()?
        .config()
        .length_units_per_meter;
    let limit = boxddd_sys::native_abi().huge(units);
    let sphere = Sphere::new(Vec3::ZERO, 1.0);
    let capsule = Capsule::new(Vec3::ZERO, Vec3::Y, 0.5);
    let hull = Hull::cylinder(1.0, 1.0, 0.0, 8)?;
    let mesh = MeshData::box_mesh(Vec3::ZERO, [1.0; 3], true)?;
    let height = HeightField::grid(2, 2, [1.0; 3], false)?;
    let compound = Compound::single_sphere(sphere, Default::default())?;
    let tree = DynamicTree::new()?;
    let ray = |fraction| RayCastInput::with_max_fraction(Vec3::ZERO, Vec3::Y, fraction);
    ray_cast_sphere(&sphere, ray(limit.next_down())?)?;
    for fraction in [limit, limit.next_up()] {
        let input = ray(fraction)?;
        let expected = Error::InvalidValue {
            context: "ray_cast.max_fraction",
            reason: InvalidValueReason::OutOfRange,
        };
        for cast in [
            ray_cast_sphere(&sphere, input),
            ray_cast_hollow_sphere(&sphere, input),
            ray_cast_capsule(&capsule, input),
            ray_cast_hull(&hull, input),
            ray_cast_mesh(&mesh, [1.0; 3], input),
            ray_cast_height_field(&height, input),
            ray_cast_compound(&compound, input),
        ] {
            assert_eq!(cast.unwrap_err(), expected);
        }
        assert_eq!(
            tree.visit_ray_cast(input, Default::default(), |_| unreachable!())
                .unwrap_err(),
            expected
        );
    }
    Ok(())
}

#[test]
fn time_of_impact_rejects_fractions_past_the_sweep() -> boxddd::Result<()> {
    Foundation::initialize_default()?;
    let sphere = ShapeProxy::sphere(1.)?;
    let sweep = Sweep::default();
    let expected = Error::InvalidValue {
        context: "time_of_impact.max_fraction",
        reason: InvalidValueReason::OutOfRange,
    };
    assert_eq!(
        TimeOfImpactInput::with_max_fraction(sphere.clone(), sphere.clone(), sweep, sweep, 2.),
        Err(expected.clone())
    );
    let mut input = TimeOfImpactInput::new(sphere.clone(), sphere, sweep, sweep)?;
    input.max_fraction = 2.;
    assert_eq!(time_of_impact(input).unwrap_err(), expected);
    Ok(())
}

#[test]
fn stationary_grid_line_rays_include_the_solid_neighbor() -> boxddd::Result<()> {
    use boxddd::{HEIGHT_FIELD_HOLE, RayCastInput, ray_cast_height_field};
    Foundation::initialize_default()?;
    for (rows, columns, origin) in [(2, 3, [1., 1., 0.5]), (3, 2, [0.5, 1., 1.])] {
        let field = HeightField::from_samples(
            rows,
            columns,
            [0.; 6],
            [1.; 3],
            Some(&[0, HEIGHT_FIELD_HOLE]),
            false,
        )?;
        let hit = ray_cast_height_field(&field, RayCastInput::new(origin, [0., -2., 0.])?)?;
        assert!(hit.hit, "{origin:?}");
        assert_eq!(hit.fraction, 0.5);
        assert_eq!(hit.point.y, 0.);
    }
    Ok(())
}

#[test]
fn extended_point_casts_preserve_hit_fractions_and_misses() -> boxddd::Result<()> {
    use boxddd::{
        Compound, SurfaceMaterial, shape_cast_compound, shape_cast_height_field, shape_cast_mesh,
    };
    Foundation::initialize_default()?;
    let field = HeightField::from_samples(2, 2, [0.; 4], [1.; 3], None, false)?;
    let mesh = MeshData::grid_mesh(2, 2, 1., 1, false)?;
    let compound = Compound::builder()
        .with_mesh(
            &mesh,
            Transform::IDENTITY,
            [1.; 3],
            [SurfaceMaterial::default()],
        )?
        .build()?;
    let overflow =
        ShapeCastInput::with_options(ShapeProxy::sphere(0.)?, [f32::MAX, 0., 0.], 2., false)?;
    for result in [
        shape_cast_height_field(&field, overflow.clone()),
        shape_cast_mesh(&mesh, [1.; 3], overflow.clone()),
        shape_cast_compound(&compound, overflow),
    ] {
        assert!(matches!(result, Err(Error::InvalidValue { .. })));
    }
    for height in [1., 2.] {
        let proxy = ShapeProxy::new(vec![Vec3::new(0.25, height, 0.25)], 0.)?;
        let reference = ShapeCastInput::new(proxy.clone(), [0., -1.5, 0.])?;
        let cast = ShapeCastInput::with_options(proxy, [0., -0.75, 0.], 2., false)?;
        let hit = shape_cast_height_field(&field, cast.clone())?;
        assert_eq!(hit.hit, height == 1., "{hit:?}");
        if hit.hit {
            assert!((hit.fraction - 4. / 3.).abs() < 1e-5, "{hit:?}");
            assert!(hit.point.y.abs() < 1e-5, "{hit:?}");
        }
        for (hit, unit) in [
            (
                shape_cast_mesh(&mesh, [1.; 3], cast.clone())?,
                shape_cast_mesh(&mesh, [1.; 3], reference.clone())?,
            ),
            (
                shape_cast_compound(&compound, cast)?,
                shape_cast_compound(&compound, reference)?,
            ),
        ] {
            assert_eq!(hit.hit, height == 1., "{hit:?}");
            assert_eq!(hit.hit, unit.hit);
            if hit.hit {
                assert_eq!(hit.fraction, 2. * unit.fraction);
                assert_eq!(hit.point, unit.point);
            }
        }
    }
    Ok(())
}

#[test]
fn extended_triangle_rays_preserve_hit_fractions_and_misses() -> boxddd::Result<()> {
    use boxddd::{
        Compound, RayCastInput, SurfaceMaterial, ray_cast_compound, ray_cast_height_field,
        ray_cast_mesh,
    };
    Foundation::initialize_default()?;
    let mesh = MeshData::grid_mesh(2, 2, 1.0, 1, false)?;
    let field = HeightField::builder(2, 2, vec![0.; 4]).build([1.; 3])?;
    let mut builder = Compound::builder();
    builder.add_mesh(
        &mesh,
        Transform::IDENTITY,
        [1.; 3],
        [SurfaceMaterial::default()],
    )?;
    let compound = builder.build()?;
    for y in [1.5, 2.5] {
        let ray = RayCastInput::with_max_fraction([0.25, y, 0.125], [0., -1., 0.], 2.)?;
        for hit in [
            ray_cast_mesh(&mesh, [1.; 3], ray)?,
            ray_cast_height_field(&field, ray)?,
            ray_cast_compound(&compound, ray)?,
        ] {
            assert_eq!(hit.hit, y == 1.5, "{hit:?}");
            if hit.hit {
                assert!((hit.fraction - 1.5).abs() < 1e-5, "{hit:?}");
                assert!(hit.point.y.abs() < 1e-5);
            }
        }
    }
    Ok(())
}

#[test]
fn extended_convex_rays_use_the_original_translation_units() -> boxddd::Result<()> {
    use boxddd::{
        RayCastInput, ray_cast_capsule, ray_cast_hollow_sphere, ray_cast_hull, ray_cast_sphere,
    };
    Foundation::initialize_default()?;
    let sphere = Sphere::new(Vec3::ZERO, 1.);
    let capsule = Capsule::new([-1., 0., 0.], Vec3::X, 1.);
    let hull = Hull::cylinder(2., 1., -1., 8)?;
    let ray = RayCastInput::with_max_fraction([0., 2.5, 0.], [0., -1., 0.], 2.)?;
    for hit in [
        ray_cast_sphere(&sphere, ray)?,
        ray_cast_hollow_sphere(&sphere, ray)?,
        ray_cast_capsule(&capsule, ray)?,
        ray_cast_hull(&hull, ray)?,
    ] {
        assert!(hit.hit);
        assert!((hit.fraction - 1.5).abs() < 1e-5, "{hit:?}");
        assert!((hit.point.y - 1.).abs() < 1e-5);
    }
    Ok(())
}

#[test]
fn extended_rays_reject_overflow_in_displacement_or_squared_length() -> boxddd::Result<()> {
    use boxddd::{RayCastInput, ray_cast_mesh};
    Foundation::initialize_default()?;
    let mesh = MeshData::grid_mesh(2, 2, 1., 1, false)?;
    for dx in [f32::MAX, 1e19] {
        let ray = RayCastInput::with_max_fraction(Vec3::ZERO, [dx, 0., 0.], 2.)?;
        assert_eq!(
            ray_cast_mesh(&mesh, [1.; 3], ray),
            Err(Error::InvalidValue {
                context: "ray_cast.translation",
                reason: InvalidValueReason::NonFinite,
            })
        );
    }
    Ok(())
}

#[test]
fn stationary_grid_line_rays_keep_both_neighbors_after_crossing_cells() -> boxddd::Result<()> {
    use boxddd::{HEIGHT_FIELD_HOLE as H, RayCastInput, ray_cast_height_field};
    Foundation::initialize_default()?;
    for (materials, origin, translation) in [
        ([H, H, 0, H], [1., 0.03125, 0.5], [0., -0.0625, 1.5]),
        ([H, 0, H, H], [0.5, 0.03125, 1.], [1.5, -0.0625, 0.]),
    ] {
        let field = HeightField::from_samples(3, 3, [0.; 9], [1.; 3], Some(&materials), false)?;
        let hit = ray_cast_height_field(&field, RayCastInput::new(origin, translation)?)?;
        assert!(hit.hit, "{origin:?}");
        assert!((hit.fraction - 0.5).abs() < 1e-6, "{hit:?}");
        assert_eq!(hit.point.y, 0.);
    }
    Ok(())
}
