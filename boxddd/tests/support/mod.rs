use boxddd::{Aabb, Compound, Foundation, Sphere, SurfaceMaterial, Vec3};
/// Run assertions from a real native visitor, including the owner-call frame.
pub fn in_callback(assertions: impl FnOnce()) {
    Foundation::initialize_default().unwrap();
    let shape =
        Compound::single_sphere(Sphere::new(Vec3::ZERO, 1.0), SurfaceMaterial::default()).unwrap();
    let mut run = Some(assertions);
    shape
        .visit_query_aabb(
            Aabb {
                lower_bound: [-2.0; 3].into(),
                upper_bound: [2.0; 3].into(),
            },
            |_| {
                run.take().unwrap()();
                false
            },
        )
        .unwrap();
    assert!(run.is_none());
}
