use boxddd::error::InvalidValueReason;
use boxddd::{BodyType, Capsule, Error, Filter, Hull, MeshData, Sphere, SurfaceMaterial};

fn foundation() -> &'static boxddd::Foundation {
    boxddd::Foundation::initialize_default().unwrap()
}

#[test]
fn shape_runtime_properties_and_geometry_can_be_updated() {
    let foundation = foundation();
    let mut world = foundation.create_world(foundation.world_def()).unwrap();
    let body = world
        .create_body(
            foundation
                .body_def_builder()
                .body_type(BodyType::Static)
                .build(),
        )
        .unwrap();
    let shape = world
        .create_sphere_shape(
            body,
            &foundation
                .shape_def_builder()
                .density(1.0)
                .friction(0.3)
                .filter(Filter {
                    category_bits: 1,
                    ..Default::default()
                })
                .build(),
            &Sphere::new([0.0, 0.0, 0.0], 0.5),
        )
        .unwrap();

    assert_eq!(world.shape_body(shape).unwrap(), body);
    assert!(!world.shape_sensor(shape).unwrap());
    world.set_shape_density(shape, 2.0, true).unwrap();
    assert_eq!(world.shape_density(shape).unwrap(), 2.0);
    world.set_shape_friction(shape, 0.7).unwrap();
    assert_eq!(world.shape_friction(shape).unwrap(), 0.7);
    world.set_shape_restitution(shape, 0.4).unwrap();
    assert_eq!(world.shape_restitution(shape).unwrap(), 0.4);

    let material = SurfaceMaterial {
        friction: 0.2,
        restitution: 0.1,
        ..Default::default()
    };
    world.set_shape_surface_material(shape, material).unwrap();
    assert_eq!(world.shape_surface_material(shape).unwrap(), material);
    assert_eq!(
        world
            .set_shape_surface_material(
                shape,
                SurfaceMaterial {
                    rolling_resistance: -0.1,
                    ..Default::default()
                }
            )
            .unwrap_err(),
        Error::InvalidValue {
            context: "surface_material.rolling_resistance",
            reason: InvalidValueReason::OutOfRange,
        }
    );

    let filter = Filter {
        category_bits: 2,
        mask_bits: 4,
        group_index: -1,
    };
    let mask_only = Filter {
        mask_bits: 4,
        ..world.shape_filter(shape).unwrap()
    };
    world.set_shape_filter(shape, mask_only, false).unwrap();
    assert_eq!(
        world.set_shape_filter(shape, filter, false),
        Err(Error::InvalidValue {
            context: "shape.filter.category_bits",
            reason: InvalidValueReason::InvalidCombination,
        })
    );
    assert_eq!(world.shape_filter(shape).unwrap(), mask_only);
    let query = boxddd::QueryFilter::new().category_bits(4).mask_bits(2);
    let bounds = world.shape_aabb(shape).unwrap();
    assert!(world.overlap_aabb(bounds, query).unwrap().is_empty());
    world.set_shape_filter(shape, filter, true).unwrap();
    assert_eq!(
        world.overlap_aabb(bounds, query).unwrap()[0].shape_id,
        shape
    );
    assert_eq!(world.shape_filter(shape).unwrap(), filter);
    world.enable_shape_sensor_events(shape, true).unwrap();
    assert!(world.shape_sensor_events_enabled(shape).unwrap());
    world.enable_shape_contact_events(shape, true).unwrap();
    assert!(world.shape_contact_events_enabled(shape).unwrap());
    world.enable_shape_pre_solve_events(shape, true).unwrap();
    assert!(world.shape_pre_solve_events_enabled(shape).unwrap());
    world.enable_shape_hit_events(shape, true).unwrap();
    assert!(world.shape_hit_events_enabled(shape).unwrap());

    let replacement_sphere = Sphere::new([1.0, 0.0, 0.0], 0.25);
    world.set_shape_sphere(shape, &replacement_sphere).unwrap();
    assert_eq!(world.shape_sphere(shape).unwrap(), replacement_sphere);
    let _ = world.shape_aabb(shape).unwrap();

    let capsule_shape = world
        .create_capsule_shape(
            body,
            &foundation.shape_def(),
            &Capsule::new([0.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.25),
        )
        .unwrap();
    let replacement_capsule = Capsule::new([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.2);
    world
        .set_shape_capsule(capsule_shape, &replacement_capsule)
        .unwrap();
    assert_eq!(
        world.shape_capsule(capsule_shape).unwrap(),
        replacement_capsule
    );

    let hull_shape = world
        .create_created_hull_shape(body, &foundation.shape_def(), &Hull::rock(0.5).unwrap())
        .unwrap();
    let new_hull = Hull::cylinder(1.0, 0.25, 0.0, 8).unwrap();
    world.set_shape_hull(hull_shape, &new_hull).unwrap();

    let mesh_shape = world
        .create_mesh_shape(
            body,
            &foundation.shape_def(),
            MeshData::box_mesh([0.0, 0.0, 0.0], [1.0, 1.0, 1.0], true).unwrap(),
            [1.0, 1.0, 1.0],
        )
        .unwrap();
    assert_eq!(
        world
            .set_shape_mesh_material(mesh_shape, 999, SurfaceMaterial::default())
            .unwrap_err(),
        Error::InvalidValue {
            context: "shape.material_index",
            reason: InvalidValueReason::OutOfRange,
        }
    );
    let mesh_material = SurfaceMaterial {
        friction: 0.9,
        restitution: 0.1,
        user_material_id: 42,
        ..Default::default()
    };
    world
        .set_shape_mesh_material(mesh_shape, 0, mesh_material)
        .unwrap();
    assert_eq!(
        world.shape_mesh_surface_material(mesh_shape, 0).unwrap(),
        mesh_material
    );
    assert_eq!(
        world
            .shape_mesh_surface_material(mesh_shape, 999)
            .unwrap_err(),
        Error::InvalidValue {
            context: "shape.material_index",
            reason: InvalidValueReason::OutOfRange,
        }
    );
    world
        .set_shape_mesh(
            mesh_shape,
            MeshData::box_mesh([0.0, 0.0, 0.0], [0.5, 0.5, 0.5], true).unwrap(),
            [1.0, 1.0, 1.0],
        )
        .unwrap();

    world.destroy_shape(shape, true).unwrap();
    assert_eq!(world.contains_shape(shape), Ok(false));
}

#[test]
fn apply_shape_wind_changes_dynamic_body_velocity_and_validates_inputs() {
    let foundation = foundation();
    let mut world = foundation
        .create_world(
            foundation
                .world_def_builder()
                .gravity([0.0, 0.0, 0.0])
                .build(),
        )
        .unwrap();
    let body = world
        .create_body(
            foundation
                .body_def_builder()
                .body_type(BodyType::Dynamic)
                .position([0.0, 0.0, 0.0])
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

    // Wind requires a previous, non-zero solver time step.
    world
        .apply_shape_wind(shape, [8.0, 0.0, 0.0], 1.0, 0.0, true)
        .unwrap();
    world.step(1.0 / 60.0, 4).unwrap().into_result().unwrap();
    assert_eq!(
        world.body_linear_velocity(body).unwrap(),
        boxddd::Vec3::ZERO
    );
    world
        .apply_shape_wind(shape, [8.0, 0.0, 0.0], 1.0, 0.0, true)
        .unwrap();
    world.step(1.0 / 60.0, 4).unwrap().into_result().unwrap();
    assert!(world.body_linear_velocity(body).unwrap().x > 0.0);

    assert_eq!(
        world
            .apply_shape_wind(shape, [f32::NAN, 0.0, 0.0], 1.0, 0.0, true)
            .unwrap_err(),
        Error::InvalidValue {
            context: "shape.wind",
            reason: InvalidValueReason::NonFinite,
        }
    );
    assert_eq!(
        world
            .apply_shape_wind(shape, [1.0, 0.0, 0.0], -1.0, 0.0, true)
            .unwrap_err(),
        Error::InvalidValue {
            context: "shape.wind_drag",
            reason: InvalidValueReason::OutOfRange,
        }
    );
}

#[test]
fn unsupported_shape_operations_fail_before_native_access() -> boxddd::Result<()> {
    use boxddd::{Compound, Vec3};
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    let body = world.create_body(f.body_def())?;
    let sphere = Sphere::new(Vec3::ZERO, 0.5);
    let capsule = Capsule::new(Vec3::ZERO, [0., 1., 0.], 0.3);
    let material = SurfaceMaterial::default();
    let compound = Compound::single_sphere(sphere, material)?;
    let id = world.create_compound_shape(body, &f.shape_def(), compound)?;
    let invalid = Error::InvalidValue {
        context: "shape.type",
        reason: InvalidValueReason::InvalidCombination,
    };
    assert_eq!(world.shape_sphere(id).unwrap_err(), invalid);
    assert_eq!(world.shape_capsule(id).unwrap_err(), invalid);
    assert_eq!(
        world.shape_closest_point(id, Vec3::ZERO).unwrap_err(),
        invalid
    );
    for result in [
        world.set_shape_friction(id, 0.1),
        world.set_shape_restitution(id, 0.1),
        world.set_shape_surface_material(id, material),
        world.set_shape_mesh_material(id, 0, material),
        world.set_shape_sphere(id, &sphere),
        world.set_shape_capsule(id, &capsule),
        world.set_shape_hull(id, &Hull::rock(0.5)?),
        world.set_shape_mesh(id, MeshData::box_mesh(Vec3::ZERO, [1.; 3], true)?, [1.; 3]),
    ] {
        assert_eq!(result.unwrap_err(), invalid);
    }
    world.shape_compound(id)?;
    assert!(world.set_shape_name(id, vec![b'a'; 65537]).is_err());
    assert!(world.set_body_name(body, vec![b'a'; 65537]).is_err());
    Ok(())
}

#[cfg(not(feature = "double-precision"))]
#[test]
fn oversized_proxies_are_rejected_on_creation_replacement_and_rotation() -> boxddd::Result<()> {
    use boxddd::{BoxHull, Quat, Vec3};
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    let body = world.create_body(f.body_def())?;
    let huge = Sphere::new(Vec3::ZERO, 60000.);
    let invalid = Error::InvalidValue {
        context: "shape.aabb",
        reason: InvalidValueReason::OutOfRange,
    };
    assert_eq!(
        world
            .create_sphere_shape(body, &f.shape_def(), &huge)
            .unwrap_err(),
        invalid
    );
    let shape =
        world.create_hull_shape(body, &f.shape_def(), &BoxHull::new(40000., 40000., 1.)?)?;
    assert_eq!(world.set_shape_sphere(shape, &huge).unwrap_err(), invalid);
    let (sin, cos) = std::f32::consts::FRAC_PI_8.sin_cos();
    let rotation = Quat::new([0., 0., sin].into(), cos);
    assert_eq!(
        world
            .set_body_transform(body, [1., 0., 0.], rotation)
            .unwrap_err(),
        invalid
    );
    world.set_body_transform(body, [1., 0., 0.], Quat::IDENTITY)?;
    Ok(())
}

#[test]
fn world_query_stops_across_trees_and_rejects_unsupported_cast_options() -> boxddd::Result<()> {
    use boxddd::{QueryFilter, ShapeCastInput, ShapeProxy, Vec3};
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    let filter = QueryFilter::default();
    let mut shapes = Vec::new();
    for kind in [BodyType::Static, BodyType::Kinematic, BodyType::Dynamic] {
        let body = world.create_body(f.body_def_builder().body_type(kind).build())?;
        shapes.push(world.create_sphere_shape(
            body,
            &f.shape_def(),
            &Sphere::new(Vec3::ZERO, 1.),
        )?);
    }
    let bounds = world.shape_aabb(shapes[0])?;
    assert_eq!(world.overlap_aabb(bounds, filter)?.len(), 3);
    let mut visits = 0;
    world.visit_overlap_aabb(bounds, filter, |_| {
        visits += 1;
        false
    })?;
    assert_eq!(visits, 1);
    let mover = Capsule::new([1.25, -1., 0.], [1.25, 1., 0.], 0.5);
    assert_eq!(world.collide_mover([0.; 3], &mover, filter)?.len(), 3);
    let mut plane_visits = 0;
    world.visit_collide_mover([0.; 3], &mover, filter, |_| {
        plane_visits += 1;
        false
    })?;
    assert_eq!(plane_visits, 1);
    for (fraction, encroach) in [(0.5, false), (1., true)] {
        let input = ShapeCastInput::with_options(
            ShapeProxy::sphere(0.2)?,
            [1., 0., 0.],
            fraction,
            encroach,
        )?;
        let error = Error::InvalidValue {
            context: "world.cast_shape",
            reason: InvalidValueReason::InvalidCombination,
        };
        assert_eq!(
            world
                .cast_shape([0.; 3], input.clone(), filter)
                .unwrap_err(),
            error
        );
        assert_eq!(
            world.cast_shape_static([0.; 3], input, filter).unwrap_err(),
            error
        );
    }
    Ok(())
}

#[test]
fn body_mover_returns_more_than_one_batch_of_planes() -> boxddd::Result<()> {
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    let body = world.create_body(f.body_def())?;
    for _ in 0..70 {
        world.create_sphere_shape(body, &f.shape_def(), &Sphere::new([0.75, 0., 0.], 0.5))?;
    }
    let capsule = Capsule::new([0., -1., 0.], [0., 1., 0.], 0.5);
    assert_eq!(
        world
            .body_collide_mover(body, [0.; 3], &capsule, Default::default())?
            .len(),
        70
    );
    Ok(())
}

#[test]
fn translated_height_field_keeps_its_upper_edge_in_the_static_tree() -> boxddd::Result<()> {
    use boxddd::{Aabb, HeightField, Pos, Quat, QueryFilter};
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    let body = world.create_body(
        f.body_def_builder()
            .body_type(BodyType::Static)
            .position(Pos::new(0., -16_777_216., 0.))
            .rotation(Quat::IDENTITY)
            .build(),
    )?;
    // The midpoint rounds down in f32 before the translation cancels the offset.
    let samples = [16_777_216., 16_777_218., 16_777_218., 16_777_218.];
    let field = HeightField::from_samples(2, 2, samples, [1.; 3], None, false)?;
    let shape = world.create_height_field_shape(body, &f.shape_def(), field)?;
    let bounds = world.shape_aabb(shape)?;
    assert!(
        bounds.lower_bound.y <= 0. && bounds.upper_bound.y >= 2.,
        "{bounds:?}"
    );
    let query = Aabb {
        lower_bound: [0.1, 1.9, 0.1].into(),
        upper_bound: [0.9, 2.1, 0.9].into(),
    };
    let hits = world.overlap_aabb(query, QueryFilter::default())?;
    assert!(hits.iter().any(|hit| hit.shape_id == shape));
    Ok(())
}

#[test]
fn tiny_height_field_overlaps_clip_to_the_only_cell() -> boxddd::Result<()> {
    use boxddd::{HeightField, QueryFilter, ShapeProxy};
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    let body = world.create_body(f.body_def())?;
    let field = HeightField::grid(2, 2, [1e-17, 1., 1.], false)?;
    let shape = world.create_height_field_shape(body, &f.shape_def(), field)?;
    let proxy = ShapeProxy::sphere(0.25)?;
    let filter = QueryFilter::default();
    for x in [0.0, -1000.0, 1000.0] {
        let origin = [x, 0.0, 0.5];
        let overlap = world.body_overlap_shape(body, origin, &proxy, filter)?;
        let hits = world.overlap_shape(origin, &proxy, filter)?;
        assert_eq!(overlap, x == 0.0);
        assert_eq!(hits.len(), usize::from(overlap));
        assert!(hits.iter().all(|hit| hit.shape_id == shape));
    }
    assert_eq!(
        world.body_closest_point(body, [0.; 3]).unwrap_err(),
        Error::InvalidValue {
            context: "body.closest_point",
            reason: InvalidValueReason::InvalidCombination,
        }
    );
    Ok(())
}

#[test]
fn transformed_hull_rejects_clamping_and_collapsed_faces() -> boxddd::Result<()> {
    use boxddd::{Quat, Transform};
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    let body = world.create_body(f.body_def())?;
    let hull = Hull::cylinder(1., 1., 0., 8)?;
    for (transform, scale) in [
        (Transform::IDENTITY, [0.001; 3]),
        (Transform::new([1e10; 3].into(), Quat::IDENTITY), [1.; 3]),
    ] {
        assert!(matches!(
            world.create_transformed_hull_shape(body, &f.shape_def(), &hull, transform, scale),
            Err(Error::InvalidValue { .. })
        ));
    }
    assert!(world.body_shapes(body)?.is_empty());
    world.create_transformed_hull_shape(
        body,
        &f.shape_def(),
        &hull,
        Transform::IDENTITY,
        [-1., 1., 1.],
    )?;
    Ok(())
}

#[test]
fn tilted_capsule_requires_room_to_rotate_for_every_moving_body() -> boxddd::Result<()> {
    use boxddd::{Quat, Vec3};
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    let (sin, cos) = std::f32::consts::FRAC_PI_8.sin_cos();
    let rotation = Quat::new([0., 0., sin].into(), cos);
    let half = if cfg!(feature = "double-precision") {
        600_000_000.0
    } else {
        60_000.0
    };
    let capsule = Capsule::new([-half, 0., 0.], [half, 0., 0.], 1.);
    let invalid = Error::InvalidValue {
        context: "shape.aabb",
        reason: InvalidValueReason::OutOfRange,
    };
    let fixed = world.create_body(f.body_def_builder().rotation(rotation).build())?;
    world.create_capsule_shape(fixed, &f.shape_def(), &capsule)?;
    for kind in [BodyType::Dynamic, BodyType::Kinematic] {
        assert_eq!(world.set_body_type(fixed, kind).unwrap_err(), invalid);
        assert_eq!(world.body_type(fixed)?, BodyType::Static);
        let moving = world.create_body(
            f.body_def_builder()
                .body_type(kind)
                .rotation(rotation)
                .bullet(kind == BodyType::Dynamic)
                .build(),
        )?;
        assert_eq!(
            world
                .create_capsule_shape(moving, &f.shape_def(), &capsule)
                .unwrap_err(),
            invalid
        );
        let shape =
            world.create_sphere_shape(moving, &f.shape_def(), &Sphere::new(Vec3::ZERO, 1.))?;
        assert_eq!(
            world.set_shape_capsule(shape, &capsule).unwrap_err(),
            invalid
        );
        assert_eq!(world.shape_type(shape)?, boxddd::ShapeType::Sphere);
    }
    Ok(())
}

#[test]
fn convex_mass_preflight_covers_hulls_capsules_and_type_changes() -> boxddd::Result<()> {
    use boxddd::{BoxHull, Transform, Vec3};
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    let dynamic = world.create_body(f.body_def_builder().body_type(BodyType::Dynamic).build())?;
    let def = f.shape_def_builder().density(f32::MAX).build();
    let hull = Hull::cylinder(2., 1., 0., 8)?;
    for result in [
        world.create_hull_shape(dynamic, &def, &BoxHull::new(1., 1., 1.)?),
        world.create_created_hull_shape(dynamic, &def, &hull),
        world.create_transformed_hull_shape(dynamic, &def, &hull, Transform::IDENTITY, [2.; 3]),
        world.create_capsule_shape(dynamic, &def, &Capsule::new(Vec3::ZERO, Vec3::Y, 1.)),
        world.create_capsule_shape(dynamic, &def, &Capsule::new(Vec3::ZERO, Vec3::ZERO, 1.)),
    ] {
        assert!(matches!(
            result,
            Err(Error::InvalidValue {
                context: "body.mass",
                reason: InvalidValueReason::NonFinite
            })
        ));
    }
    assert!(world.body_shapes(dynamic)?.is_empty());
    let fixed = world.create_body(f.body_def())?;
    let id = world.create_created_hull_shape(fixed, &def, &hull)?;
    assert!(world.set_body_type(fixed, BodyType::Dynamic).is_err());
    assert_eq!(world.body_type(fixed)?, BodyType::Static);
    world.set_shape_density(id, 1., true)?;
    world.set_body_type(fixed, BodyType::Dynamic)?;
    assert!(world.set_shape_density(id, f32::MAX, true).is_err());
    assert_eq!(world.shape_density(id)?, 1.);
    Ok(())
}

#[test]
fn borrowed_height_field_queries_match_owned_triangles() -> boxddd::Result<()> {
    use boxddd::{Aabb, HeightField};
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    let body = world.create_body(f.body_def())?;
    let field = HeightField::builder(2, 2, vec![0., 0., 0., 10.]).build([1.; 3])?;
    let edge = Aabb {
        lower_bound: [1., -1., 0.].into(),
        upper_bound: [2., 11., 1.].into(),
    };
    let high = Aabb {
        lower_bound: [0.8, 8., 0.8].into(),
        upper_bound: [0.99, 10., 0.99].into(),
    };
    let on_edge = field.query_triangles(edge)?;
    let sloped = field.query_triangles(high)?;
    assert_eq!(on_edge.len(), 2);
    assert_eq!(sloped.len(), 1);
    let shape = world.create_height_field_shape(body, &f.shape_def(), field)?;
    let view = world.shape_height_field(shape)?;
    assert_eq!(view.query_triangles(edge)?, on_edge);
    assert_eq!(view.query_triangles(high)?, sloped);
    Ok(())
}

#[test]
fn invalid_box_hulls_cannot_be_attached_to_a_body() -> boxddd::Result<()> {
    use boxddd::{BoxHull, Quat, Transform, Vec3};
    let foundation = foundation();
    let mut world = foundation.create_world(foundation.world_def())?;
    let body = world.create_body(foundation.body_def())?;
    let def = foundation.shape_def();
    let far = Transform::new(Vec3::new(f32::MAX, 0., 0.), Quat::IDENTITY);
    for hull in [
        BoxHull::scaled([1.; 3], far, [2., 1., 1.]),
        BoxHull::offset(1., 1., 1., [33_554_432., 0., 0.]),
    ] {
        let result = hull.and_then(|hull| world.create_hull_shape(body, &def, &hull));
        assert!(matches!(result, Err(Error::InvalidValue { .. })));
    }
    assert!(world.body_shapes(body)?.is_empty());
    world.create_hull_shape(body, &def, &BoxHull::cube(1.)?)?;
    Ok(())
}

#[test]
fn body_queries_reject_unrepresentable_relative_transforms() -> boxddd::Result<()> {
    use boxddd::{Pos, Quat, QueryFilter, ShapeCastInput, ShapeProxy, Vec3, WorldTransform};
    let foundation = foundation();
    let mut world = foundation.create_world(foundation.world_def())?;
    let body = world.create_body(foundation.body_def())?;
    let shape =
        world.create_sphere_shape(body, &foundation.shape_def(), &Sphere::new(Vec3::ZERO, 1.))?;
    let filter = QueryFilter::default();
    let mover = Capsule::new(Vec3::ZERO, Vec3::Y, 0.25);
    let proxy = ShapeProxy::sphere(0.25)?;
    for distance in [
        Pos::from([f32::MAX, 0., 0.]).x,
        #[cfg(feature = "double-precision")]
        1e39,
    ] {
        let origin = Pos::new(-distance, 0., 0.);
        let far = WorldTransform::new(Pos::new(distance, 0., 0.), Quat::IDENTITY);
        let near = WorldTransform::new(origin, Quat::IDENTITY);
        let cast = ShapeCastInput::new(proxy.clone(), Vec3::X)?;
        let invalid = world
            .body_cast_ray_with_options(body, origin, Vec3::X, filter, 1., far)
            .unwrap_err();
        assert!(matches!(invalid, Error::InvalidValue { .. }));
        assert_eq!(
            world
                .body_cast_ray_with_transform(body, origin, Vec3::X, filter, far)
                .unwrap_err(),
            invalid
        );
        assert_eq!(
            world
                .body_overlap_shape_with_transform(body, origin, &proxy, filter, far)
                .unwrap_err(),
            invalid
        );
        assert_eq!(
            world
                .body_cast_shape_with_transform(body, origin, cast, filter, far)
                .unwrap_err(),
            invalid
        );
        assert_eq!(
            world
                .body_collide_mover_with_transform(body, origin, &mover, filter, far)
                .unwrap_err(),
            invalid
        );
        for (start, end) in [(near, far), (far, near)] {
            assert_eq!(
                world
                    .body_time_of_impact_mover(body, origin, &mover, Vec3::X, filter, start, end)
                    .unwrap_err(),
                invalid
            );
        }
        world.body_cast_ray_with_transform(body, origin, Vec3::X, filter, near)?;
    }
    #[cfg(feature = "double-precision")]
    assert!(matches!(
        world.shape_cast_ray(shape, Pos::new(-1e39, 0., 0.), Vec3::X),
        Err(Error::InvalidValue { .. })
    ));
    assert!(
        world
            .shape_cast_ray(shape, [-2., 0., 0.], [4., 0., 0.])?
            .is_some()
    );
    Ok(())
}

#[test]
fn world_casts_reject_overflow_before_visiting_rotated_shapes() -> boxddd::Result<()> {
    use boxddd::{Pos, Quat, QueryFilter, ShapeCastInput, ShapeProxy, Vec3};
    let foundation = foundation();
    let mut world = foundation.create_world(foundation.world_def())?;
    let body = world.create_body(
        foundation
            .body_def_builder()
            .body_type(BodyType::Static)
            .rotation(Quat::new(Vec3::Z, 0.))
            .build(),
    )?;
    world.create_sphere_shape(body, &foundation.shape_def(), &Sphere::new(Vec3::ZERO, 1.))?;
    let filter = QueryFilter::default();
    let huge = Vec3::new(f32::MAX, 0., 0.);
    for (origin, translation) in [
        (Pos::ZERO, huge),
        (Pos::from(huge), Vec3::X),
        #[cfg(feature = "double-precision")]
        (Pos::new(1e39, 0., 0.), Vec3::X),
    ] {
        let cast = ShapeCastInput::new(ShapeProxy::sphere(0.25)?, translation)?;
        let mut hits = Vec::new();
        for result in [
            world.cast_ray_into(origin, translation, filter, &mut hits),
            world.cast_shape_into(origin, cast.clone(), filter, &mut hits),
            world.visit_cast_ray(origin, translation, filter, |_| panic!()),
            world.visit_cast_ray_static(origin, translation, filter, |_| panic!()),
            world.visit_cast_shape(origin, cast.clone(), filter, |_| panic!()),
            world.visit_cast_shape_static(origin, cast.clone(), filter, |_| panic!()),
        ] {
            assert!(matches!(result, Err(Error::InvalidValue { .. })));
        }
        for result in [
            world.cast_ray(origin, translation, filter),
            world.cast_ray_static(origin, translation, filter),
            world.cast_shape(origin, cast.clone(), filter),
            world.cast_shape_static(origin, cast, filter),
        ] {
            assert!(matches!(result, Err(Error::InvalidValue { .. })));
        }
        assert!(matches!(
            world.cast_ray_closest(origin, translation, filter),
            Err(Error::InvalidValue { .. })
        ));
    }
    Ok(())
}

#[test]
fn body_and_shape_queries_check_rotated_origins_and_sweeps() -> boxddd::Result<()> {
    use boxddd::{Pos, Quat, QueryFilter, ShapeCastInput, ShapeProxy, Vec3};
    let foundation = foundation();
    let mut world = foundation.create_world(foundation.world_def())?;
    let body = world.create_body(
        foundation
            .body_def_builder()
            .rotation(Quat::new(Vec3::Z, 0.))
            .build(),
    )?;
    let shape =
        world.create_sphere_shape(body, &foundation.shape_def(), &Sphere::new(Vec3::ZERO, 1.))?;
    let filter = QueryFilter::default();
    let huge = Vec3::new(f32::MAX, 0., 0.);
    for (origin, translation) in [(Pos::from(huge), Vec3::X), (Pos::ZERO, huge)] {
        assert!(matches!(
            world.body_cast_ray(body, origin, translation, filter),
            Err(Error::InvalidValue { .. })
        ));
        assert!(matches!(
            world.shape_cast_ray(shape, origin, translation),
            Err(Error::InvalidValue { .. })
        ));
        let cast = ShapeCastInput::new(ShapeProxy::sphere(0.25)?, translation)?;
        assert!(matches!(
            world.body_cast_shape(body, origin, cast, filter),
            Err(Error::InvalidValue { .. })
        ));
    }
    let cast = ShapeCastInput::with_options(ShapeProxy::sphere(0.25)?, [1e38, 0., 0.], 4., false)?;
    assert!(matches!(
        world.body_cast_shape(body, Pos::ZERO, cast, filter),
        Err(Error::InvalidValue { .. })
    ));
    Ok(())
}

#[path = "../support/height_field.rs"]
mod height_field;

#[test]
fn borrowed_height_field_includes_internal_grid_touches() -> boxddd::Result<()> {
    let foundation = foundation();
    let mut world = foundation.create_world(foundation.world_def())?;
    let body = world.create_body(foundation.body_def())?;
    height_field::check_internal_boundaries(|field, bounds| {
        let shape = world.create_height_field_shape(body, &foundation.shape_def(), field)?;
        world.shape_height_field(shape)?.query_triangles(bounds)
    })
}

#[test]
fn extended_body_point_casts_preserve_hit_fractions_and_misses() -> boxddd::Result<()> {
    use boxddd::{
        Compound, HeightField, Pos, Quat, QueryFilter, ShapeCastInput, ShapeProxy, Transform, Vec3,
        WorldTransform,
    };
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    let mesh = MeshData::grid_mesh(2, 2, 1., 1, false)?;
    let compound = Compound::builder()
        .with_mesh(
            &mesh,
            Transform::IDENTITY,
            [1.; 3],
            [SurfaceMaterial::default()],
        )?
        .build()?;
    let field = HeightField::from_samples(2, 2, [0.; 4], [1.; 3], None, false)?;
    let field_body = world.create_body(f.body_def())?;
    let mesh_body = world.create_body(f.body_def())?;
    let compound_body = world.create_body(f.body_def())?;
    let def = f.shape_def();
    for (body, shape) in [
        (
            field_body,
            world.create_height_field_shape(field_body, &def, field)?,
        ),
        (
            mesh_body,
            world.create_mesh_shape(mesh_body, &def, mesh, [1.; 3])?,
        ),
        (
            compound_body,
            world.create_compound_shape(compound_body, &def, compound)?,
        ),
    ] {
        let filter = QueryFilter::default();
        let cast = |y, radius| {
            let proxy = ShapeProxy::new([Vec3::new(0.25, y, 0.25)], radius)?;
            ShapeCastInput::with_options(proxy, [0., -0.75, 0.], 2., false)
        };
        let hit = world
            .body_cast_shape(body, Pos::ZERO, cast(1., 0.)?, filter)?
            .unwrap();
        assert_eq!(hit.shape_id, shape);
        assert!((hit.fraction - 4. / 3.).abs() < 1e-5, "{hit:?}");
        assert!(hit.point.y.abs() < 1e-5, "{hit:?}");
        assert!(
            world
                .body_cast_shape(body, Pos::ZERO, cast(2., 0.)?, filter)?
                .is_none()
        );

        // The one-unit start offset is smaller than a world-space ULP here.
        let far = Pos::new(0., 1e20, 0.);
        let xf = WorldTransform::new(far, Quat::IDENTITY);
        let moved = world
            .body_cast_shape_with_transform(body, far, cast(1., 0.)?, filter, xf)?
            .unwrap();
        assert_eq!(moved.fraction, hit.fraction);
        assert_eq!(moved.point.y, far.y);

        // A finite radius takes the native shape-cast path, including its contact tolerance.
        let sphere = cast(1., 0.1)?;
        let unit = ShapeCastInput::new(sphere.proxy.clone(), [0., -1.5, 0.])?;
        let extended = world
            .body_cast_shape(body, Pos::ZERO, sphere, filter)?
            .unwrap();
        let reference = world
            .body_cast_shape(body, Pos::ZERO, unit, filter)?
            .unwrap();
        assert_eq!(extended.fraction, 2. * reference.fraction);
        assert_eq!(extended.point, reference.point);
    }
    Ok(())
}

#[test]
fn rotated_large_offset_height_field_bounds_enclose_f32_transformed_vertex() -> boxddd::Result<()> {
    use boxddd::{
        Aabb, HeightField, Pos, Quat, QueryFilter, Transform, Vec3, compute_height_field_aabb,
    };
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    let field = HeightField::from_samples(2, 2, [16_777_216.0; 4], [1.0; 3], None, false)?;
    let q = Quat::new(Vec3::new(0.0, 0.0, 0.70710677), 0.70710677);
    let p_vec = Vec3::new(16_777_215.0, 0.0, 0.0);
    let standalone = compute_height_field_aabb(&field, Transform::new(p_vec, q))?;
    let body = world.create_body(
        f.body_def_builder()
            .position(Pos::from(p_vec))
            .rotation(q)
            .build(),
    )?;
    let shape = world.create_height_field_shape(body, &f.shape_def(), field)?;
    let vertex = world.body_world_point(body, Vec3::new(0.0, 16_777_216.0, 0.0))?;
    #[cfg(feature = "double-precision")]
    let [vx, vy, vz] = [vertex.x, vertex.y, vertex.z];
    #[cfg(not(feature = "double-precision"))]
    let [vx, vy, vz] = [
        f64::from(vertex.x),
        f64::from(vertex.y),
        f64::from(vertex.z),
    ];

    assert!(
        f64::from(standalone.lower_bound.x) <= vx && vx <= f64::from(standalone.upper_bound.x),
        "standalone={standalone:?}, vertex={vertex:?}"
    );
    assert!(
        f64::from(standalone.lower_bound.y) <= vy && vy <= f64::from(standalone.upper_bound.y),
        "standalone={standalone:?}, vertex={vertex:?}"
    );
    assert!(
        f64::from(standalone.lower_bound.z) <= vz && vz <= f64::from(standalone.upper_bound.z),
        "standalone={standalone:?}, vertex={vertex:?}"
    );

    let shape_aabb = world.shape_aabb(shape)?;
    assert!(
        f64::from(shape_aabb.lower_bound.x) <= vx && vx <= f64::from(shape_aabb.upper_bound.x),
        "shape_aabb={shape_aabb:?}, vertex={vertex:?}"
    );
    assert!(
        f64::from(shape_aabb.lower_bound.y) <= vy && vy <= f64::from(shape_aabb.upper_bound.y),
        "shape_aabb={shape_aabb:?}, vertex={vertex:?}"
    );
    assert!(
        f64::from(shape_aabb.lower_bound.z) <= vz && vz <= f64::from(shape_aabb.upper_bound.z),
        "shape_aabb={shape_aabb:?}, vertex={vertex:?}"
    );

    let query = Aabb {
        lower_bound: Vec3::new((vx - 0.01) as f32, (vy - 0.01) as f32, (vz - 0.01) as f32),
        upper_bound: Vec3::new((vx + 0.01) as f32, (vy + 0.01) as f32, (vz + 0.01) as f32),
    };
    let hits = world.overlap_aabb(query, QueryFilter::default())?;
    assert!(
        hits.iter().any(|hit| hit.shape_id == shape),
        "expected rotated heightfield hit around {vertex:?}, shape_aabb={shape_aabb:?}, hits={hits:?}"
    );
    Ok(())
}
