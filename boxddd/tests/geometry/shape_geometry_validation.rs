use boxddd::error::InvalidValueReason;
use boxddd::{
    BoxHull, Capsule, Compound, Error, HeightField, Hull, MeshData, MeshDataOptions, Sphere,
    SurfaceMaterial, Transform, Vec3,
};

fn foundation() -> &'static boxddd::Foundation {
    boxddd::Foundation::initialize_default().unwrap()
}

#[test]
fn surface_material_default_matches_box3d_default() {
    let material = SurfaceMaterial::default();
    assert_eq!(material.friction, 0.6);
    assert_eq!(material.restitution, 0.0);
    assert_eq!(material.rolling_resistance, 0.0);
    assert_eq!(material.tangent_velocity, Vec3::ZERO);
}

#[test]
fn value_and_resource_geometry_reject_invalid_inputs() {
    let foundation = foundation();
    assert_eq!(
        Capsule::new(Vec3::ZERO, Vec3::X, f32::NAN).validate(),
        Err(Error::InvalidValue {
            context: "capsule.radius",
            reason: InvalidValueReason::NonFinite,
        })
    );
    assert_eq!(
        Sphere::new(Vec3::ZERO, 0.0).validate(),
        Err(Error::InvalidValue {
            context: "sphere.radius",
            reason: InvalidValueReason::OutOfRange,
        })
    );
    assert!(Hull::from_points([Vec3::ZERO, Vec3::X, Vec3::Y], 8).is_err());
    assert!(Hull::cylinder(1.0, 1.0, 0.0, 2).is_err());
    assert!(Hull::cylinder(1.0, 1.0, 0.0, 33).is_err());
    assert_eq!(
        Hull::cone(1.0, 0.0, 1.0, 4).unwrap_err(),
        Error::InvalidValue {
            context: "hull.cone.radius1",
            reason: InvalidValueReason::OutOfRange,
        }
    );
    assert_eq!(
        Hull::cone(1.0, 1.0, 0.0, 4).unwrap_err(),
        Error::InvalidValue {
            context: "hull.cone.radius2",
            reason: InvalidValueReason::OutOfRange,
        }
    );
    for slices in [3, 33] {
        assert_eq!(
            Hull::cone(1.0, 1.0, 1.0, slices).unwrap_err(),
            Error::InvalidValue {
                context: "hull.cone.slices",
                reason: InvalidValueReason::OutOfRange,
            }
        );
    }
    assert_eq!(
        BoxHull::cube(0.0).unwrap_err(),
        Error::InvalidValue {
            context: "box_hull.half_width",
            reason: InvalidValueReason::OutOfRange,
        }
    );
    assert_eq!(
        BoxHull::new(1.0, f32::NAN, 1.0).unwrap_err(),
        Error::InvalidValue {
            context: "box_hull.half_widths",
            reason: InvalidValueReason::NonFinite,
        }
    );
    assert_eq!(
        BoxHull::offset(1.0, 1.0, 1.0, [f32::INFINITY, 0.0, 0.0]).unwrap_err(),
        Error::InvalidValue {
            context: "box_hull.offset",
            reason: InvalidValueReason::NonFinite,
        }
    );
    assert_eq!(
        BoxHull::transformed(
            1.0,
            1.0,
            1.0,
            Transform::new(Vec3::ZERO, boxddd::Quat::new(Vec3::ZERO, 0.0)),
        )
        .unwrap_err(),
        Error::InvalidValue {
            context: "box_hull.transform",
            reason: InvalidValueReason::Malformed,
        }
    );
    assert_eq!(
        BoxHull::scaled([1.0, 1.0, 1.0], Transform::IDENTITY, [1.0, f32::NAN, 1.0],).unwrap_err(),
        Error::InvalidValue {
            context: "box_hull.post_scale",
            reason: InvalidValueReason::NonFinite,
        }
    );
    assert!(MeshData::box_mesh(Vec3::ZERO, [1.0, 0.0, 1.0], true).is_err());
    assert!(
        MeshData::from_triangles(
            vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            vec![0, 1, 3],
            None,
            MeshDataOptions::default(),
        )
        .is_err()
    );
    assert!(
        MeshData::from_triangles(
            vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            vec![0, 1, 2],
            Some(&[0, 1]),
            MeshDataOptions::default(),
        )
        .is_err()
    );
    assert!(
        MeshData::from_triangles(
            vec![Vec3::ZERO, Vec3::X, Vec3::new(2.0, 0.0, 0.0)],
            vec![0, 1, 2],
            None,
            MeshDataOptions::default(),
        )
        .is_err()
    );
    assert!(
        MeshData::from_triangles(
            vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            vec![0, 1, 2],
            None,
            MeshDataOptions::default().weld_tolerance(f32::NAN),
        )
        .is_err()
    );
    assert!(MeshData::wave_mesh(2, 2, 1.0, f32::NAN, 1.0, 1.0).is_err());
    assert!(MeshData::torus_mesh(2, 8, 1.0, 0.25).is_err());
    assert!(MeshData::hollow_box_mesh(Vec3::ZERO, [1.0, 0.0, 1.0]).is_err());
    assert!(MeshData::platform_mesh(Vec3::ZERO, 1.0, 0.0, 2.0).is_err());
    assert!(HeightField::grid(1, 2, [1.0, 1.0, 1.0], false).is_err());
    assert!(
        HeightField::from_samples(2, 2, vec![0.0, 1.0, 2.0], [1.0, 1.0, 1.0], None, false).is_err()
    );
    assert!(
        HeightField::from_samples(
            2,
            2,
            vec![0.0, 1.0, 2.0, f32::NAN],
            [1.0, 1.0, 1.0],
            None,
            false,
        )
        .is_err()
    );
    assert!(
        HeightField::from_samples(
            2,
            2,
            vec![0.0, 1.0, 2.0, 3.0],
            [1.0, 1.0, 1.0],
            Some(&[0, 1]),
            false,
        )
        .is_err()
    );
    assert!(HeightField::wave(2, 2, [1.0, 1.0, 1.0], f32::NAN, 1.0, false).is_err());
    assert!(
        Compound::single_sphere(
            Sphere::new(Vec3::ZERO, f32::INFINITY),
            SurfaceMaterial::default()
        )
        .is_err()
    );
    assert!(Compound::builder().build().is_err());
    let mesh = MeshData::box_mesh(Vec3::ZERO, [1.0, 1.0, 1.0], true).unwrap();
    let mut compound_builder = Compound::builder();
    compound_builder
        .add_sphere(Sphere::new(Vec3::ZERO, 0.25), SurfaceMaterial::default())
        .unwrap();
    assert!(
        compound_builder
            .add_mesh(
                &mesh,
                Transform::IDENTITY,
                [0.0, 1.0, 1.0],
                [SurfaceMaterial::default()],
            )
            .is_err()
    );
    assert_eq!(
        SurfaceMaterial {
            friction: -1.0,
            ..Default::default()
        }
        .validate(),
        Err(Error::InvalidValue {
            context: "surface_material.friction",
            reason: InvalidValueReason::OutOfRange,
        })
    );
    assert_eq!(
        SurfaceMaterial {
            restitution: -1.0,
            ..Default::default()
        }
        .validate(),
        Err(Error::InvalidValue {
            context: "surface_material.restitution",
            reason: InvalidValueReason::OutOfRange,
        })
    );
    assert_eq!(
        SurfaceMaterial {
            rolling_resistance: -1.0,
            ..Default::default()
        }
        .validate(),
        Err(Error::InvalidValue {
            context: "surface_material.rolling_resistance",
            reason: InvalidValueReason::OutOfRange,
        })
    );
    assert_eq!(
        foundation
            .shape_def_builder()
            .friction(-1.0)
            .build()
            .validate()
            .unwrap_err(),
        Error::InvalidValue {
            context: "surface_material.friction",
            reason: InvalidValueReason::OutOfRange,
        }
    );
    assert_eq!(
        foundation
            .shape_def_builder()
            .restitution(-1.0)
            .build()
            .validate()
            .unwrap_err(),
        Error::InvalidValue {
            context: "surface_material.restitution",
            reason: InvalidValueReason::OutOfRange,
        }
    );
}

#[test]
fn native_layout_limits_fail_before_cooking() {
    use boxddd::shapes::{validate_grid_mesh_layout, validate_height_field_layout};
    foundation();
    assert!(validate_grid_mesh_layout(2, 3, 255).is_ok());
    assert!(validate_grid_mesh_layout(2, 3, 256).is_err());
    assert!(validate_height_field_layout(2, 3).is_ok());
    for (x, z) in [(4096, 4096), (i32::MAX, 2), (65536, 65536)] {
        assert!(validate_grid_mesh_layout(x, z, 1).is_err());
        assert!(MeshData::grid_mesh(x, z, 1.0, 1, false).is_err());
        assert!(MeshData::wave_mesh(x, z, 1.0, 1.0, 1.0, 1.0).is_err());
        assert!(MeshData::torus_mesh(x, z, 1.0, 0.25).is_err());
    }
    // Isolate the triangle count, float scratch and aligned blob bounds.
    for (n, context) in [
        (32769, "height_field.triangle_count"),
        (24000, "height_field.heights"),
        (21000, "height_field.layout"),
    ] {
        assert_eq!(
            validate_height_field_layout(n, n),
            Err(Error::InvalidValue {
                context,
                reason: InvalidValueReason::OutOfRange
            })
        );
        let scale = [1.0; 3];
        assert!(HeightField::grid(n, n, scale, false).is_err());
        assert!(HeightField::wave(n, n, scale, 1.0, 1.0, false).is_err());
        assert_eq!(
            HeightField::from_samples(n, n, [], scale, None, false).unwrap_err(),
            Error::InvalidValue {
                context,
                reason: InvalidValueReason::OutOfRange
            }
        );
    }
}

#[test]
fn welding_checks_the_rounded_cell_and_neighbor_margin() {
    foundation();
    let cook = |options| {
        MeshData::from_triangles([Vec3::ZERO, Vec3::X, Vec3::Y], [0, 1, 2], None, options)
    };
    let weld = MeshDataOptions::new().weld_vertices(true);
    for tolerance in [f32::MAX, 1e-30, 2.0_f32.powi(-32)] {
        assert!(matches!(
            cook(weld.weld_tolerance(tolerance)),
            Err(Error::InvalidValue {
                reason: InvalidValueReason::OutOfRange,
                ..
            })
        ));
    }
    assert!(cook(weld.weld_tolerance(0.001)).is_ok());
    assert!(cook(weld.weld_tolerance(0.0)).is_ok());
    assert!(cook(weld.weld_vertices(false).weld_tolerance(1e-30)).is_ok());
}

#[test]
fn collapsed_caps_and_thin_hulls_fail_safely() {
    foundation();
    assert!(Hull::cylinder(1.0, 1.0, 1e8, 8).is_err());
    assert!(Hull::cylinder(8.0, 1.0, 1e8, 8).is_err());
    assert!(Hull::cone(1.0, f32::MAX, 1.0, 8).is_err());
    assert!(Hull::cylinder(f32::MAX, 1.0, f32::MAX, 8).is_err());
    assert!(Hull::cylinder(1e-20, 1.0, 0.0, 8).is_err());
    assert!(Hull::cone(1e-20, 1.0, 0.5, 8).is_err());
    assert!(Hull::cone(1.0, 1e-20, 1e-20, 8).is_err());
    assert_eq!(
        Hull::cone(2.0, 1.0, 0.5, 8)
            .unwrap()
            .as_hull_data()
            .vertexCount,
        16
    );
}

#[test]
fn mesh_scale_threshold_matches_across_queries_and_collision() -> boxddd::Result<()> {
    use boxddd::shapes::validate_mesh_scale;
    foundation();
    let mesh = MeshData::box_mesh(Vec3::ZERO, [1.0; 3], true)?;
    let min = boxddd_sys::native_abi().min_scale;
    for x in [min, -min, min * 0.5, -min * 0.5, 0.0, f32::NAN] {
        let scale = Vec3::new(x, 1.0, 1.0);
        let expected = x.abs() >= min;
        assert_eq!(validate_mesh_scale(scale).is_ok(), expected);
        assert_eq!(
            boxddd::compute_mesh_aabb(&mesh, Transform::IDENTITY, scale).is_ok(),
            expected
        );
        assert_eq!(
            mesh.query_triangles(
                boxddd::Aabb {
                    lower_bound: Vec3::ZERO,
                    upper_bound: Vec3::X
                },
                scale
            )
            .is_ok(),
            expected
        );
    }
    Ok(())
}

#[test]
fn shape_definition_limits_apply_before_native_creation() -> boxddd::Result<()> {
    let foundation = foundation();
    let mut world = foundation.create_world(foundation.world_def())?;
    let body = world.create_body(foundation.body_def())?;
    let sphere = Sphere::new(Vec3::ZERO, 1.0);
    let mut def = foundation.shape_def();
    def.materials = vec![SurfaceMaterial::default(); 256];
    def.name = Some("é".repeat(32 * 1024));
    def.validate()?;
    def.materials.push(SurfaceMaterial::default());
    let expected = Error::InvalidValue {
        context: "shape.materials",
        reason: InvalidValueReason::OutOfRange,
    };
    assert_eq!(def.validate().unwrap_err(), expected);
    assert_eq!(
        world.create_sphere_shape(body, &def, &sphere).unwrap_err(),
        expected
    );
    def.materials.pop();
    def.name.as_mut().unwrap().push('x');
    let expected = Error::InvalidValue {
        context: "shape.name",
        reason: InvalidValueReason::OutOfRange,
    };
    assert_eq!(def.validate().unwrap_err(), expected);
    assert_eq!(
        world.create_sphere_shape(body, &def, &sphere).unwrap_err(),
        expected
    );
    Ok(())
}

#[test]
fn transformed_hull_rejects_collapsed_faces_and_overflow() -> boxddd::Result<()> {
    use boxddd::Quat;
    foundation();
    let hull = Hull::cylinder(1.0, 1.0, 0.0, 8)?;
    let translated = Transform::new([1e10; 3].into(), Quat::IDENTITY);
    assert_eq!(
        hull.clone_transformed(translated, [1.0; 3]).unwrap_err(),
        Error::InvalidValue {
            context: "hull.face_area",
            reason: InvalidValueReason::OutOfRange,
        }
    );
    for scale in [[1e15; 3], [-1e15; 3], [0.0; 3]] {
        assert!(matches!(
            hull.clone_transformed(Transform::IDENTITY, scale),
            Err(Error::InvalidValue { .. })
        ));
    }
    let rotated = Transform::new(Vec3::X, Quat::between_unit_vectors(Vec3::Y, Vec3::Z)?);
    hull.clone_transformed(rotated, [-1.0, 2.0, 0.5])?;
    Ok(())
}

#[test]
fn transformed_tetrahedron_needs_a_strictly_interior_center() -> boxddd::Result<()> {
    let foundation = foundation();
    let hull = Hull::from_points([Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z], 4)?;
    let transform = Transform::new(Vec3::new(8_388_608., 0., 0.), boxddd::Quat::IDENTITY);
    let expected = Error::InvalidValue {
        context: "hull.center_separation",
        reason: InvalidValueReason::OutOfRange,
    };
    assert_eq!(
        hull.clone_transformed(transform, [1.; 3]).unwrap_err(),
        expected
    );
    let mut world = foundation.create_world(foundation.world_def())?;
    let body = world.create_body(foundation.body_def())?;
    assert_eq!(
        world.create_transformed_hull_shape(
            body,
            &foundation.shape_def(),
            &hull,
            transform,
            [1.; 3]
        ),
        Err(expected)
    );
    assert!(world.body_shapes(body)?.is_empty());
    Ok(())
}

#[test]
fn compound_rejects_overflow_in_child_bounds_or_span() -> boxddd::Result<()> {
    foundation();
    let material = SurfaceMaterial::default();
    let far = Vec3::new(f32::MAX, 0., 0.);
    for center in [far, Vec3::ZERO] {
        assert!(matches!(
            Compound::single_sphere(Sphere::new(center, f32::MAX), material),
            Err(Error::InvalidValue { .. })
        ));
    }
    let mut builder = Compound::builder();
    assert!(matches!(
        builder.add_capsule(Capsule::new(Vec3::ZERO, Vec3::Y, f32::MAX), material),
        Err(Error::InvalidValue { .. })
    ));
    let mesh = MeshData::grid_mesh(3, 3, 2., 1, false)?;
    assert!(matches!(
        builder.add_mesh(&mesh, Transform::IDENTITY, [f32::MAX; 3], [material]),
        Err(Error::InvalidValue { .. })
    ));
    builder.add_sphere(Sphere::new(Vec3::ZERO, 1.), material)?;
    assert_eq!(builder.build()?.child_count(), 1);
    Ok(())
}

#[test]
fn compound_layout_includes_each_aligned_shared_blob() -> boxddd::Result<()> {
    use boxddd::shapes::validate_compound_layout;
    foundation();
    let large = 1usize << 30;
    validate_compound_layout(2, 512, 1, [large])?;
    assert_eq!(
        validate_compound_layout(2, 512, 1, [large, large - 1024]),
        Err(Error::InvalidValue {
            context: "compound.layout",
            reason: InvalidValueReason::OutOfRange,
        })
    );
    Ok(())
}

#[test]
fn compound_material_cap_counts_distinct_records_across_children() -> boxddd::Result<()> {
    foundation();
    let mesh = MeshData::from_triangles(
        [Vec3::ZERO, Vec3::X, Vec3::Y],
        [0, 1, 2],
        Some(&[255]),
        MeshDataOptions::new(),
    )?;
    assert_eq!(mesh.material_count(), 256);
    let build = |restitution| -> boxddd::Result<Compound> {
        let mut builder = Compound::builder();
        for i in 0..256 {
            let materials: [_; 256] = std::array::from_fn(|j| SurfaceMaterial {
                // Repeat record zero in the final slot, leaving 65,535 unique records.
                user_material_id: ((256 * i + j) % 65535) as u64,
                ..Default::default()
            });
            let transform = Transform::new(Vec3::new(i as f32, 0.0, 0.0), boxddd::Quat::IDENTITY);
            builder.add_mesh(&mesh, transform, [1.0; 3], materials)?;
        }
        builder.add_sphere(
            Sphere::new(Vec3::ZERO, 1.0),
            SurfaceMaterial {
                restitution,
                ..Default::default()
            },
        )?;
        builder.build()
    };
    let compound = build(0.0)?;
    assert_eq!(compound.material_count(), 65535);
    assert_eq!(compound.shared_mesh_count(), 1);
    // The native byte comparison distinguishes negative zero from positive zero.
    assert_eq!(
        build(-0.0).unwrap_err(),
        Error::InvalidValue {
            context: "compound.materials",
            reason: InvalidValueReason::OutOfRange,
        }
    );
    Ok(())
}

#[test]
fn vertex_ring_rejects_more_than_u16_boundary_entries() -> boxddd::Result<()> {
    foundation();
    // Separate spokes share only the center, so each triangle contributes two cliffs.
    const TRIANGLES: i32 = 32_768;
    let mut vertices = vec![Vec3::ZERO];
    let mut indices = Vec::with_capacity(3 * TRIANGLES as usize);
    for i in 0..2 * TRIANGLES {
        let angle = i as f32 * std::f32::consts::PI / TRIANGLES as f32;
        vertices.push(Vec3::new(angle.cos(), angle.sin(), 0.0));
    }
    for i in 0..TRIANGLES {
        indices.extend([0, 2 * i + 1, 2 * i + 2]);
    }
    let options = MeshDataOptions::new()
        .identify_edges(true)
        .weld_vertices(false);
    assert_eq!(
        MeshData::from_triangles(vertices, indices, None, options).unwrap_err(),
        Error::NativeFailure
    );
    Ok(())
}

#[test]
fn height_field_checks_quantized_slopes_and_flat_normals() -> boxddd::Result<()> {
    foundation();
    let invalid = Error::InvalidValue {
        context: "height_field.scale",
        reason: InvalidValueReason::OutOfRange,
    };
    for (samples, scale) in [
        ([0.; 4], Vec3::new(1e-9, 1., 1e-9)),
        ([0., 1., 0., 1.], Vec3::new(1., 1e37, 100.)),
        ([0., 1., 1., 0.], Vec3::new(1., 1.4e19, 1.)),
        ([0., 0., 1., 1.], Vec3::new(100., 1e37, 1.)),
        ([0., 1., -1., 0.], Vec3::new(0.1, 1e19, 0.1)),
    ] {
        let field = HeightField::from_samples(2, 2, samples, scale, None, false);
        assert_eq!(field.unwrap_err(), invalid);
    }
    assert_eq!(
        HeightField::grid(2, 2, [1e-20, 1., 1e-20], false).unwrap_err(),
        invalid
    );
    assert_eq!(
        HeightField::wave(3, 3, [1., 1e37, 100.], 0.25, 0.25, false).unwrap_err(),
        invalid
    );
    HeightField::from_samples(2, 2, [1e30; 4], [1.; 3], None, false)?;
    HeightField::from_samples(2, 3, [0., 1., 2., 0., 1., 2.], [1., 1e19, 1.], None, false)?;
    Ok(())
}

#[test]
fn hull_checks_shifted_points_and_tolerance_before_cooking() {
    foundation();
    let far = Vec3::new(f32::MAX, 0., 0.);
    assert_eq!(
        Hull::from_points([Vec3::ZERO, far, Vec3::Y, Vec3::Z], 4).unwrap_err(),
        Error::InvalidValue {
            context: "hull.points",
            reason: InvalidValueReason::OutOfRange,
        }
    );
    assert!(matches!(
        Hull::from_points([far, Vec3::new(-f32::MAX, 0., 0.), Vec3::Y, Vec3::Z], 4),
        Err(Error::InvalidValue { .. })
    ));
    assert_eq!(
        Hull::from_points([Vec3::ZERO; 4], 4).unwrap_err(),
        Error::NativeFailure
    );
}

#[test]
fn quick_hull_rejects_unrepresentable_initial_edges() {
    foundation();
    for extent in [1e-25, 1e-20, 1e20] {
        let points = [
            Vec3::ZERO,
            Vec3::new(extent, 0., 0.),
            Vec3::new(0., extent, 0.),
            Vec3::new(0., 0., extent),
        ];
        assert!(matches!(
            Hull::from_points(points, 4),
            Err(Error::InvalidValue { .. })
        ));
    }
    for dimension in [1e-25, f32::MAX] {
        for hull in [
            Hull::rock(dimension),
            Hull::cylinder(dimension, 1., 0., 8),
            Hull::cylinder(1., dimension, 0., 8),
            Hull::cone(1., 1., dimension, 8),
        ] {
            assert!(matches!(hull, Err(Error::InvalidValue { .. })));
        }
    }
}

#[test]
fn minimum_box_half_width_recovers_a_zero_scale_axis() -> boxddd::Result<()> {
    foundation();
    let scaled = BoxHull::scale_box([1.; 3], Transform::IDENTITY, [0., 1., 1.], 0.1)?;
    assert_eq!(scaled.half_widths, Vec3::new(0.1, 1., 1.));
    Ok(())
}

#[test]
fn box_hulls_reject_collapsed_planes_and_nonfinite_derived_geometry() {
    use boxddd::Quat;
    foundation();
    let far = Transform::new(Vec3::new(f32::MAX, 0., 0.), Quat::IDENTITY);
    let scale = Vec3::new(2., 1., 1.);
    let offset = Vec3::new(33_554_432., 0., 0.);
    for result in [
        BoxHull::scaled([1.; 3], far, scale),
        BoxHull::offset(1., 1., 1., offset),
        BoxHull::transformed(1., 1., 1., Transform::new(offset, Quat::IDENTITY)),
        BoxHull::cube(1e9),
        BoxHull::new(1e20, 1e20, 1e20),
        BoxHull::scaled([f32::MAX, 1., 1.], Transform::IDENTITY, scale),
    ] {
        assert!(matches!(result, Err(Error::InvalidValue { .. })));
    }
    for xf in [far, Transform::new(offset, Quat::IDENTITY)] {
        assert!(matches!(
            BoxHull::scale_box([1.; 3], xf, scale, 0.1),
            Err(Error::InvalidValue { .. })
        ));
    }
}

#[test]
fn tetrahedron_rejects_rounded_center_and_overflowing_inertia() -> boxddd::Result<()> {
    foundation();
    let x = 8_388_608.;
    let points = [
        Vec3::new(x, 0., 0.),
        Vec3::new(x + 1., 0., 0.),
        Vec3::new(x, 1., 0.),
        Vec3::new(x, 0., 1.),
    ];
    assert!(Hull::from_points(points, 4).is_err());
    let hull = Hull::from_points([Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z], 4)?;
    assert!(
        hull.clone_transformed(Transform::IDENTITY, [5e7; 3])
            .is_err()
    );
    Ok(())
}

#[test]
fn compound_rejects_overflow_in_center_sum_and_combined_span() -> boxddd::Result<()> {
    foundation();
    let material = SurfaceMaterial::default();
    assert!(matches!(
        Compound::single_sphere(Sphere::new([2e38, 0., 0.], 1.), material),
        Err(Error::InvalidValue { .. })
    ));
    let builder = Compound::builder()
        .with_sphere(Sphere::new([-1.5e38, 0., 0.], 5e37), material)?
        .with_sphere(Sphere::new([1.5e38, 0., 0.], 5e37), material)?;
    assert!(matches!(builder.build(), Err(Error::InvalidValue { .. })));
    Ok(())
}
