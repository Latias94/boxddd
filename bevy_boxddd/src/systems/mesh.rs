//! Bake a child pose into mesh vertices while retaining native mesh shapes.

use super::{ShapeLocalTransform, to_boxddd_vec3, transform_local_point};
use crate::components::mesh_grid_counts;
use bevy_math::Vec3;
use boxddd::{MeshData, MeshDataOptions};

fn validated_mesh_scale(scale: Vec3) -> boxddd::Result<Vec3> {
    boxddd::shapes::validate_mesh_scale(to_boxddd_vec3(scale))?;
    Ok(scale)
}

// Box3D scales along the body axes. For a rotated child the descriptor's
// scale must be applied in child space first, then the rigid transform.
pub(super) fn box_mesh(
    center: Vec3,
    extent: Vec3,
    scale: Vec3,
    identify_edges: bool,
    local: ShapeLocalTransform,
) -> boxddd::Result<(MeshData, Vec3)> {
    let scale = validated_mesh_scale(scale)?;
    if local == ShapeLocalTransform::IDENTITY {
        let mesh = MeshData::box_mesh(
            to_boxddd_vec3(center),
            to_boxddd_vec3(extent),
            identify_edges,
        )?;
        return Ok((mesh, scale));
    }
    let Vec3 { x, y, z } = extent;
    let vertices = [
        [x, y, z],
        [-x, y, z],
        [-x, -y, z],
        [x, -y, z],
        [x, y, -z],
        [-x, y, -z],
        [-x, -y, -z],
        [x, -y, -z],
    ]
    .map(|v| {
        to_boxddd_vec3(transform_local_point(
            local,
            (center + Vec3::from(v)) * scale,
        ))
    });
    let indices = [
        0, 1, 3, 1, 2, 3, // front
        0, 4, 1, 1, 4, 5, // top
        0, 3, 7, 4, 0, 7, // right
        4, 7, 5, 6, 5, 7, // back
        1, 5, 2, 6, 2, 5, // left
        3, 2, 7, 6, 7, 2, // bottom
    ];
    let options = MeshDataOptions::new().identify_edges(identify_edges);
    Ok((
        MeshData::from_triangles(vertices, indices, None, options)?,
        Vec3::ONE,
    ))
}

pub(super) fn grid_mesh(
    x_count: i32,
    z_count: i32,
    cell_width: f32,
    material_count: i32,
    scale: Vec3,
    identify_edges: bool,
    local: ShapeLocalTransform,
) -> boxddd::Result<(MeshData, Vec3)> {
    let (vertex_count, index_count) =
        mesh_grid_counts(x_count, z_count, material_count, identify_edges)?;
    let scale = validated_mesh_scale(scale)?;
    if local == ShapeLocalTransform::IDENTITY {
        let mesh =
            MeshData::grid_mesh(x_count, z_count, cell_width, material_count, identify_edges)?;
        return Ok((mesh, scale));
    }
    // Match Box3D's centered grid, shared vertices, winding and per-cell materials.
    let mut vertices = Vec::with_capacity(vertex_count);
    let mut indices = Vec::with_capacity(index_count);
    let mut materials = Vec::with_capacity(index_count / 3);
    for x in 0..=x_count {
        for z in 0..=z_count {
            let point = Vec3::new(
                x as f32 - 0.5 * x_count as f32,
                0.0,
                z as f32 - 0.5 * z_count as f32,
            ) * cell_width;
            vertices.push(to_boxddd_vec3(transform_local_point(local, point * scale)));
            if x < x_count && z < z_count {
                let a = x * (z_count + 1) + z;
                let b = a + z_count + 1;
                indices.extend([a, a + 1, b + 1, b + 1, b, a]);
                let material = ((x * z_count + z) % material_count) as u8;
                materials.extend([material, material]);
            }
        }
    }
    let mesh = MeshData::builder(vertices, indices)
        .material_indices(materials)
        .use_median_split(true)
        .identify_edges(identify_edges)
        .build()?;
    Ok((mesh, Vec3::ONE))
}
