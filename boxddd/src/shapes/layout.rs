//! Upper bounds for the pinned Box3D cookers, before cloning or allocating inputs.
use crate::core::validation;
use crate::error::{Error, InvalidValueReason, Result};
use crate::types::Vec3;
use boxddd_sys::ffi;

const LIMIT: usize = if isize::MAX as usize > i32::MAX as usize {
    i32::MAX as usize
} else {
    isize::MAX as usize
};

fn range(context: &'static str) -> Error {
    validation::invalid(context, InvalidValueReason::OutOfRange)
}

// Counts and offsets are also signed ints in C. Check each product before
// alignment so even the rounding addition is safe on a 32-bit target.
pub(crate) fn allocation(context: &'static str, count: usize, stride: usize) -> Result<usize> {
    count
        .checked_mul(stride)
        .filter(|&n| n <= LIMIT)
        .ok_or_else(|| range(context))
}

fn blob(context: &'static str, sections: &[usize]) -> Result<()> {
    check_sections(context, sections.iter().copied())
}

fn check_sections(context: &'static str, sections: impl IntoIterator<Item = usize>) -> Result<()> {
    let mut total = 0usize;
    for size in sections {
        total = size
            .checked_next_multiple_of(8)
            .and_then(|aligned| total.checked_add(aligned))
            .filter(|&n| n <= LIMIT)
            .ok_or_else(|| range(context))?;
    }
    Ok(())
}

pub(super) fn hull_points(point_count: usize) -> Result<i32> {
    const CONTEXT: &str = "hull.points";
    if !(4..=LIMIT - 4).contains(&point_count) {
        return Err(range(CONTEXT));
    }
    let vertex = validation::native_abi().qh_vertex_size;
    let ptr = size_of::<usize>();
    // b3ComputeHullWorkSizes caps every other array at the maximum live hull.
    // A half-edge has five pointers and an int. A face includes the conflict
    // sentinel vertex and the final index/flag pair, padded to pointer alignment.
    let edge = 6 * ptr;
    let face = 4 * ptr
        + size_of::<ffi::b3Plane>()
        + size_of::<ffi::b3Vec3>()
        + 3 * size_of::<i32>()
        + vertex
        + (size_of::<i32>() + 1).next_multiple_of(ptr);
    let m = ffi::B3_MAX_HULL_VERTICES as usize;
    blob(
        CONTEXT,
        &[
            allocation(CONTEXT, point_count + 4, vertex)?,
            (24 * m - 48).max(48) * edge,
            (5 * m - 10).max(16) * face,
            (3 * m - 6).max(6) * ptr,     // horizon
            (3 * m - 6).max(6) * ptr,     // cone
            (2 * m - 4).max(4) * ptr,     // merged faces
            (2 * m - 4).max(4) * 4 * ptr, // b3HorizonFrame
            allocation(CONTEXT, point_count, size_of::<ffi::b3Vec3>())?,
        ],
    )?;
    Ok(point_count as i32)
}

/// Checks a conservative bound on compound storage before cooking. Count every
/// child material slot, but supply each shared hull or mesh byte count only once.
pub fn validate_compound_layout(
    child_count: usize,
    material_slots: usize,
    unique_materials: usize,
    shared_geometry_bytes: impl IntoIterator<Item = usize>,
) -> Result<()> {
    if !(1..ffi::B3_MAX_CHILD_SHAPES as usize).contains(&child_count) {
        return Err(range("compound.children"));
    }
    if material_slots < child_count
        || !(1..=material_slots.min(u16::MAX as usize)).contains(&unique_materials)
    {
        return Err(range("compound.materials"));
    }
    let abi = validation::native_abi();
    let bytes = |count, stride| allocation("compound.layout", count, stride);
    // Staging uses the full slot count, even when the packed table is shared.
    bytes(material_slots, size_of::<ffi::b3SurfaceMaterial>())?;
    // Bound the dense tree and each instance by their largest native stride.
    // Convex children store their material index inline. Counting it again
    // here conservatively covers the separate mesh indirection array.
    let sections = [
        abi.compound_header_size,
        bytes(2 * child_count, abi.compound_node_size)?,
        bytes(unique_materials, size_of::<ffi::b3SurfaceMaterial>())?,
        bytes(child_count, abi.compound_child_size)?,
        bytes(material_slots, size_of::<u16>())?,
    ];
    check_sections(
        "compound.layout",
        sections.into_iter().chain(shared_geometry_bytes),
    )
}

/// Checks the generated grid dimensions and material count, allowing for edge identification.
pub fn validate_grid_mesh_layout(x_count: i32, z_count: i32, material_count: i32) -> Result<()> {
    grid(x_count, z_count, material_count, true)
}

/// Checks the generated grid dimensions, material count, and optional edge-identification layout.
pub fn validate_grid_mesh_layout_with_options(
    x_count: i32,
    z_count: i32,
    material_count: i32,
    identify_edges: bool,
) -> Result<()> {
    grid(x_count, z_count, material_count, identify_edges)
}

pub(super) fn grid(x: i32, z: i32, materials: i32, edges: bool) -> Result<()> {
    if x < 2 {
        return Err(range("mesh.grid.x_count"));
    }
    if z < 2 {
        return Err(range("mesh.grid.z_count"));
    }
    if !(1..=u8::MAX as i32).contains(&materials) {
        return Err(range("mesh.grid.material_count"));
    }
    let (x, z) = (x as usize, z as usize);
    let vertices = allocation("mesh.vertices", x + 1, z + 1)?;
    let cells = allocation("mesh.cells", x, z)?;
    mesh(
        vertices,
        allocation("mesh.triangles", cells, 2)?,
        edges,
        false,
    )
}

pub(super) fn torus(radial: i32, tubular: i32) -> Result<()> {
    let vertices = allocation("mesh.vertices", radial as usize, tubular as usize)?;
    let triangles = allocation("mesh.triangles", vertices, 2)?;
    let indices = allocation("mesh.indices", triangles, 3)?;
    // b3Array_Push doubles both buffers, starting at eight elements.
    allocation(
        "mesh.vertices",
        vertices.max(8).next_power_of_two(),
        size_of::<ffi::b3Vec3>(),
    )?;
    allocation(
        "mesh.indices",
        indices.max(8).next_power_of_two(),
        size_of::<i32>(),
    )?;
    mesh(vertices, triangles, true, false)
}

pub(super) fn mesh(vertices: usize, triangles: usize, edges: bool, weld: bool) -> Result<()> {
    let bytes = |count, stride| allocation("mesh.layout", count, stride);
    let vec_size = size_of::<ffi::b3Vec3>();
    let int_size = size_of::<i32>();
    let vertex_bytes = bytes(vertices, vec_size)?;
    let indices = bytes(triangles, 3)?;
    bytes(indices, int_size)?;
    // b3Primitive contains the AABB, center, triangle index and three padded bin indices.
    bytes(
        triangles,
        size_of::<ffi::b3AABB>() + vec_size + 2 * int_size,
    )?;
    let nodes = bytes(2 * triangles - 1, size_of::<ffi::b3MeshNode>())?;
    let triangle_bytes = bytes(triangles, size_of::<ffi::b3MeshTriangle>())?;
    if weld {
        bytes(vertices, 2 * int_size)?; // b3VertexNode, also covers the int mapping
        // verstable reserves power-of-two buckets at 90% load. Each holds a
        // u64 key and int value (up to 16 bytes), plus u16 metadata and four sentinels.
        let buckets = (vertices * 10).div_ceil(9).max(8).next_power_of_two();
        let table = bytes(buckets, 16 + size_of::<u16>())?;
        blob("mesh.weld_table", &[table, 4 * size_of::<u16>()])?;
    }
    let (angles, flags, starts, rings) = if edges {
        // Edge records, fan/edge indices, normals and paired angle slots.
        bytes(indices, 5 * int_size)?;
        bytes(triangles, vec_size)?;
        bytes((indices / 2).next_multiple_of(4), 2 * int_size)?;
        let starts = bytes(vertices + 1, int_size)?;
        // Two fan entries and at most two cliff entries per directed edge.
        // 12 * triangleCount is already a multiple of four for the SIMD encoder.
        let entries = bytes(indices, 4)?;
        bytes(entries, size_of::<f32>())?;
        let rings = bytes(vertices + entries, size_of::<u16>())?;
        (indices, vertices, starts, rings)
    } else {
        (0, 0, 0, 0)
    };
    // b3CreateMesh, followed by b3AppendVertexRings. Use the pre-weld counts
    // and a full binary BVH even if cooking later removes triangles.
    blob(
        "mesh.layout",
        &[
            size_of::<ffi::b3MeshData>(),
            nodes,
            vertex_bytes,
            triangle_bytes,
            triangles,
            triangles,
            angles,
            flags,
            starts,
            rings,
        ],
    )
}

/// Checks sample, cell and triangle counts, scratch buffers and aligned native storage.
pub fn validate_height_field_layout(row_count: i32, column_count: i32) -> Result<()> {
    height_count(row_count, column_count).map(|_| ())
}

pub(super) fn height_count(rows: i32, cols: i32) -> Result<usize> {
    if rows < 2 {
        return Err(range("height_field.row_count"));
    }
    if cols < 2 {
        return Err(range("height_field.column_count"));
    }
    let (rows, cols) = (rows as usize, cols as usize);
    let samples = allocation("height_field.sample_count", rows, cols)?;
    let cells = allocation("height_field.cell_count", rows - 1, cols - 1)?;
    let triangles = allocation("height_field.triangle_count", cells, 2)?;
    allocation("height_field.heights", samples, size_of::<f32>())?;
    blob(
        "height_field.layout",
        &[
            size_of::<ffi::b3HeightFieldData>(),
            samples * size_of::<u16>(),
            cells,
            triangles,
            samples.div_ceil(8),
        ],
    )?;
    Ok(samples)
}

/// Validates a signed mesh scale without silently clamping any component to Box3D's minimum.
pub fn validate_mesh_scale(scale: Vec3) -> Result<Vec3> {
    validation::vec3("shape.scale", scale)?;
    let min = ffi::B3_MIN_SCALE as f32;
    if [scale.x, scale.y, scale.z]
        .into_iter()
        .any(|s| s.abs() < min)
    {
        Err(range("shape.scale"))
    } else {
        Ok(scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quickhull_budget_includes_fixed_workspace() -> Result<()> {
        crate::Foundation::initialize_default()?;
        let vertex = validation::native_abi().qh_vertex_size;
        let variable_only = (LIMIT - 4 * vertex) / (vertex + size_of::<ffi::b3Vec3>());
        assert_eq!(hull_points(4)?, 4);
        for count in [
            3,
            variable_only,
            100_000_000,
            i32::MAX as usize - 2,
            usize::MAX,
        ] {
            assert_eq!(hull_points(count), Err(range("hull.points")));
        }
        Ok(())
    }

    #[test]
    fn compound_budget_checks_aligned_sections_and_unique_materials() -> Result<()> {
        crate::Foundation::initialize_default()?;
        validate_compound_layout(256, 65536, 65535, [128])?;
        assert_eq!(
            validate_compound_layout(256, 65536, 65536, [128]),
            Err(range("compound.materials"))
        );
        assert_eq!(
            validate_compound_layout(2, 2, 1, [LIMIT / 2, LIMIT / 2]),
            Err(range("compound.layout"))
        );
        assert!(validate_compound_layout(1, 1, 1, [usize::MAX]).is_err());
        Ok(())
    }

    #[test]
    fn indexed_mesh_budget_includes_optional_cooking_storage() -> Result<()> {
        crate::Foundation::initialize_default()?;
        // The raw arrays fit, but the next power-of-two hash table does not.
        mesh(65_000_000, 1, false, false)?;
        assert!(mesh(65_000_000, 1, false, true).is_err());
        // The base blob fits until boundary edges and vertex rings are included.
        mesh(3, 21_000_000, false, false)?;
        assert!(mesh(3, 21_000_000, true, false).is_err());
        assert!(blob("alignment", &[LIMIT - 7, 1]).is_err());
        Ok(())
    }
}
