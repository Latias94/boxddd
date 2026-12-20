use boxddd::{
    Capsule, Compound, Foundation, HeightField, MeshData, ShapeProxy, Sphere, SurfaceMaterial,
    Transform, Vec3, overlap_capsule, overlap_compound, overlap_height_field, overlap_mesh,
    overlap_sphere,
};

#[test]
fn overlap_helpers_cover_value_and_resource_shapes() {
    Foundation::initialize_default().unwrap();
    let proxy = ShapeProxy::sphere(0.25).unwrap();
    let sphere = Sphere::new(Vec3::ZERO, 1.0);
    assert!(overlap_sphere(&sphere, Transform::IDENTITY, &proxy).unwrap());

    let capsule = Capsule::new([0.0, -1.0, 0.0], [0.0, 1.0, 0.0], 0.25);
    assert!(overlap_capsule(&capsule, Transform::IDENTITY, &proxy).unwrap());

    let mesh = MeshData::box_mesh(Vec3::ZERO, [1.0, 1.0, 1.0], true).unwrap();
    let _ = overlap_mesh(&mesh, [1.0, 1.0, 1.0], Transform::IDENTITY, &proxy).unwrap();

    let height = HeightField::grid(4, 4, [1.0, 1.0, 1.0], false).unwrap();
    let _ = overlap_height_field(&height, Transform::IDENTITY, &proxy).unwrap();

    let compound =
        Compound::single_sphere(Sphere::new(Vec3::ZERO, 0.5), SurfaceMaterial::default()).unwrap();
    assert!(overlap_compound(&compound, Transform::IDENTITY, &proxy).unwrap());
}

#[test]
fn height_field_queries_reject_unsafe_grid_coordinates_and_skip_distant_bounds()
-> boxddd::Result<()> {
    use boxddd::error::InvalidValueReason;
    use boxddd::{
        Error, Quat, RayCastInput, ShapeCastInput, ray_cast_height_field, shape_cast_height_field,
    };
    Foundation::initialize_default()?;
    let tiny = HeightField::grid(3, 3, [1e-12, 1.0, 1e-5], false)?;
    let distant = Transform::new(Vec3::new(1e30, 0.0, 0.0), Quat::IDENTITY);
    assert!(!overlap_height_field(
        &tiny,
        distant,
        &ShapeProxy::sphere(1.0)?
    )?);
    let far = Vec3::new(1e30, 1.0, 0.0);
    assert!(!ray_cast_height_field(&tiny, RayCastInput::new(far, Vec3::Y)?)?.hit);
    let proxy = ShapeProxy::new(vec![far], 0.5)?;
    assert!(!shape_cast_height_field(&tiny, ShapeCastInput::new(proxy, Vec3::Y)?)?.hit);
    let huge = ShapeProxy::sphere(1e30)?;
    let expected = Error::InvalidValue {
        context: "height_field.query_bounds",
        reason: InvalidValueReason::OutOfRange,
    };
    assert_eq!(
        overlap_height_field(&tiny, Transform::IDENTITY, &huge).unwrap_err(),
        expected
    );
    assert_eq!(
        shape_cast_height_field(&tiny, ShapeCastInput::new(huge, Vec3::Y)?).unwrap_err(),
        expected
    );
    assert_eq!(
        ray_cast_height_field(&tiny, RayCastInput::new([-1.0, 0.0, 0.0], [2.0, 0.0, 0.0])?)
            .unwrap_err(),
        expected
    );
    let regular = HeightField::grid(3, 3, [1.0; 3], false)?;
    assert_eq!(
        overlap_height_field(&regular, Transform::IDENTITY, &ShapeProxy::sphere(1e8)?).unwrap_err(),
        expected
    );
    assert!(HeightField::grid(3, 3, [f32::MAX, 1.0, 1.0], false).is_err());
    Ok(())
}

#[test]
fn height_field_queries_use_local_coordinates_and_quantized_triangles() -> boxddd::Result<()> {
    use boxddd::{
        Aabb, Quat, RayCastInput, ShapeCastInput, compute_height_field_aabb, ray_cast_height_field,
        shape_cast_height_field,
    };
    Foundation::initialize_default()?;
    let field = HeightField::grid(3, 3, [1.0; 3], false)?;
    let transform = Transform::new(Vec3::new(10.0, 0.0, 3.0), Quat::new(Vec3::Y, 0.0));
    let point = Vec3::new(9.5, 0.0, 2.5);
    assert!(overlap_height_field(
        &field,
        transform,
        &ShapeProxy::new(vec![point], 0.1)?
    )?);
    let origin = Vec3::new(0.5, 1.0, 0.5);
    let translation = Vec3::new(0.0, -2.0, 0.0);
    let ray = ray_cast_height_field(&field, RayCastInput::new(origin, translation)?)?;
    assert!(ray.hit);
    assert!(
        shape_cast_height_field(
            &field,
            ShapeCastInput::new(ShapeProxy::new(vec![origin], 0.1)?, translation)?
        )?
        .hit
    );
    let bounds = compute_height_field_aabb(&field, Transform::IDENTITY)?;
    assert!(bounds.lower_bound.y < 0.0);
    let narrow = Aabb {
        lower_bound: Vec3::new(0.0, -512.0 / 65535.0, 0.0),
        upper_bound: Vec3::new(2.0, -0.001, 2.0),
    };
    let triangles = field.query_triangles(narrow)?;
    assert_eq!(triangles.len(), 8);
    for vertex in triangles
        .iter()
        .flat_map(|triangle| [triangle.a, triangle.b, triangle.c])
    {
        assert_eq!(vertex.y, bounds.lower_bound.y);
        assert!(vertex.y >= narrow.lower_bound.y && vertex.y <= bounds.upper_bound.y);
    }
    Ok(())
}

#[test]
fn height_field_bounds_enclose_samples_after_rounding() -> boxddd::Result<()> {
    use boxddd::{Quat, compute_height_field_aabb};
    Foundation::initialize_default()?;
    let heights = [-0.001, -0.001, -0.001, 65_536.];
    let field = HeightField::from_samples(2, 2, heights, [1.; 3], None, false)?;
    let local = compute_height_field_aabb(&field, Transform::IDENTITY)?;
    assert_eq!(local.lower_bound.y, heights[0]);
    assert!(local.upper_bound.y >= heights[3]);

    // A half turn around Z gives an independent, exact reference in f64.
    let xf = Transform::new(Vec3::new(0.1, 0.1, 0.1), Quat::new(Vec3::Z, 0.));
    let bounds = compute_height_field_aabb(&field, xf)?;
    let (lo, hi) = (bounds.lower_bound, bounds.upper_bound);
    for (i, height) in heights.into_iter().enumerate() {
        let x = f64::from(xf.p.x) - (i % 2) as f64;
        let y = f64::from(xf.p.y) - f64::from(height);
        let z = f64::from(xf.p.z) + (i / 2) as f64;
        assert!(f64::from(lo.x) <= x && x <= f64::from(hi.x));
        assert!(f64::from(lo.y) <= y && y <= f64::from(hi.y));
        assert!(f64::from(lo.z) <= z && z <= f64::from(hi.z));
    }
    Ok(())
}

#[test]
fn transformed_compound_rejects_nonfinite_bounds() -> boxddd::Result<()> {
    use boxddd::{Error, Quat, compute_compound_aabb};
    Foundation::initialize_default()?;
    let compound =
        Compound::single_sphere(Sphere::new(Vec3::ZERO, 1e38), SurfaceMaterial::default())?;
    let xf = Transform::new(Vec3::new(f32::MAX, 0., 0.), Quat::IDENTITY);
    assert!(matches!(
        compute_compound_aabb(&compound, xf),
        Err(Error::InvalidValue { .. })
    ));
    Ok(())
}

#[test]
fn shape_distance_handles_huge_separation_without_gjk_overflow_assert() -> boxddd::Result<()> {
    use boxddd::{DistanceInput, Quat, shape_distance};
    Foundation::initialize_default()?;
    let input = DistanceInput::new(
        ShapeProxy::sphere(1.0)?,
        ShapeProxy::sphere(1.0)?,
        Transform::new(Vec3::new(1e20, 0.0, 0.0), Quat::IDENTITY),
    )?;
    let out = shape_distance(input)?;
    assert!(out.distance.is_finite() && out.distance > 1e19, "{out:?}");
    assert!((out.normal.x - 1.0).abs() < 1e-5, "{out:?}");
    Ok(())
}

#[test]
fn time_of_impact_returns_failed_cleanly_when_f32_root_resolution_exhausts() -> boxddd::Result<()> {
    use boxddd::{Quat, Sweep, TimeOfImpactInput, TimeOfImpactState, time_of_impact};
    Foundation::initialize_default()?;
    let input = TimeOfImpactInput::new(
        ShapeProxy::sphere(1.0)?,
        ShapeProxy::sphere(1.0 + 2.0_f32.powi(-9))?,
        Sweep::new(
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::ZERO,
            Quat::IDENTITY,
            Quat::IDENTITY,
        )?,
        Sweep::new(
            Vec3::ZERO,
            Vec3::new(131_072.0, 0.0, 0.0),
            Vec3::new(-131_072.0, 0.0, 0.0),
            Quat::IDENTITY,
            Quat::IDENTITY,
        )?,
    )?;
    let out = time_of_impact(input)?;
    assert!(
        matches!(
            out.state,
            TimeOfImpactState::Failed | TimeOfImpactState::Hit
        ),
        "{out:?}"
    );
    assert!(out.fraction.is_finite());
    Ok(())
}
