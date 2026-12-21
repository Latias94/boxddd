use boxddd::{Aabb, HEIGHT_FIELD_HOLE, HeightField, MeshTriangleHit};

pub fn check_internal_boundaries(
    mut query: impl FnMut(HeightField, Aabb) -> boxddd::Result<Vec<MeshTriangleHit>>,
) -> boxddd::Result<()> {
    let column = Aabb {
        lower_bound: [1., -1., 0.].into(),
        upper_bound: [1.5, 1., 1.].into(),
    };
    let row = Aabb {
        lower_bound: [0., -1., 1.].into(),
        upper_bound: [1., 1., 1.5].into(),
    };
    let vertex = Aabb {
        lower_bound: [1., -1., 1.].into(),
        upper_bound: [1., 1., 1.].into(),
    };
    let hole = [0, HEIGHT_FIELD_HOLE];
    for (rows, cols, materials, bounds, expected) in [
        (2, 3, None, column, &[0, 1, 2, 3][..]),
        (3, 2, None, row, &[0, 1, 2, 3]),
        (3, 3, None, vertex, &[0, 1, 2, 3, 4, 5, 6, 7]),
        (2, 3, Some(hole.as_slice()), column, &[0, 1]),
    ] {
        let heights = vec![0.; (rows * cols) as usize];
        let field = HeightField::from_samples(rows, cols, heights, [1.; 3], materials, false)?;
        let mut indices: Vec<_> = query(field, bounds)?
            .into_iter()
            .map(|hit| hit.triangle_index)
            .collect();
        indices.sort_unstable();
        assert_eq!(indices, expected, "{rows}x{cols}, {materials:?}");
    }
    Ok(())
}
