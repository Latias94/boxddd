use super::{cleanup_local_owner, create_native_owner};
use super::{layout, validate_mesh_scale};
use crate::core::foundation::OrdinaryLease;
use crate::core::{callback_state, validation};
use crate::error::{Error, InvalidValueReason, Result};
use crate::types::{Aabb, Matrix3, Transform, Vec3, vec3_cross, vec3_dot};
use boxddd_sys::ffi;
use std::marker::PhantomData;
use std::ptr::NonNull;
use std::rc::Rc;

#[derive(Debug)]
/// Owned convex hull data allocated by Box3D.
///
/// Hull values own native memory and are intentionally not `Send` or `Sync`.
pub struct Hull {
    inner: Option<HullInner>,
}

#[derive(Debug)]
struct HullInner {
    raw: NonNull<ffi::b3HullData>,
    _foundation_lease: OrdinaryLease,
    _not_send_sync: PhantomData<Rc<()>>,
}

impl HullInner {
    fn destroy(self) {
        let owner = callback_state::RetainOnUnwind::new(self);
        unsafe { ffi::b3DestroyHull(owner.raw.as_ptr()) };
        owner.finish();
    }
}

fn validate_initial_edge(context: &'static str, edge: Vec3) -> Result<()> {
    let squared = vec3_dot(edge, edge);
    if squared > 0.0 && squared.is_finite() && squared.recip().is_finite() {
        Ok(())
    } else {
        Err(validation::invalid(context, InvalidValueReason::OutOfRange))
    }
}

fn validate_hull_dimension(context: &'static str, value: f32) -> Result<()> {
    validation::finite(context, value)?;
    if !(1e-18..=f32::MAX / 32.0).contains(&value) {
        return Err(validation::invalid(context, InvalidValueReason::OutOfRange));
    }
    validate_initial_edge(context, Vec3::new(2.0 * value, 0.0, 0.0))
}

fn validate_quick_hull(points: &[Vec3]) -> Result<()> {
    let origin = points[0];
    let mut minima = [Vec3::ZERO; 3];
    let mut maxima = [Vec3::ZERO; 3];
    let components = |point: Vec3| [point.x, point.y, point.z];
    for point in points {
        let shifted = point.minus(origin);
        validation::vec3("hull.points", shifted)?;
        for (axis, value) in components(shifted).into_iter().enumerate() {
            if value < components(minima[axis])[axis] {
                minima[axis] = shifted;
            } else if value > components(maxima[axis])[axis] {
                maxima[axis] = shifted;
            }
        }
    }
    let lower = Vec3::new(minima[0].x, minima[1].y, minima[2].z);
    let upper = Vec3::new(maxima[0].x, maxima[1].y, maxima[2].z);
    let max_abs = Vec3::new(
        upper.x.max(-lower.x),
        upper.y.max(-lower.y),
        upper.z.max(-lower.z),
    );
    let max_sum = max_abs.x + max_abs.y + max_abs.z;
    let max_coord = max_abs.x.max(max_abs.y).max(max_abs.z);
    let max_distance = (3.0_f32.sqrt() * max_coord).min(max_sum);
    let tolerance = (3.0 * max_distance * 1.01 + max_coord) * f32::EPSILON;
    let min_radius = 4.0 * tolerance;
    let min_outside = 2.0 * min_radius;
    let limit = min_outside + 3.0 * f32::EPSILON;
    let intermediates = [
        max_sum,
        max_distance,
        tolerance,
        min_radius,
        min_outside,
        limit,
    ];
    if !intermediates.into_iter().all(f32::is_finite)
        || (max_coord > 0.0 && tolerance == 0.0)
        || min_radius >= limit
    {
        return Err(validation::invalid(
            "hull.points",
            InvalidValueReason::OutOfRange,
        ));
    }
    let spans = components(upper.minus(lower));
    let mut longest = 0;
    for axis in [1, 2] {
        if spans[axis] > spans[longest] {
            longest = axis;
        }
    }
    if spans[longest] > 2.0 * tolerance {
        validate_initial_edge("hull.points", maxima[longest].minus(minima[longest]))?;
    }
    Ok(())
}

impl Hull {
    /// Builds a convex hull from points with an upper bound on generated vertices.
    /// `max_vertex_count` must be in `4..=B3_MAX_HULL_VERTICES` so a tetrahedron fits.
    pub fn from_points(points: impl AsRef<[Vec3]>, max_vertex_count: i32) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        let points = points.as_ref();
        let point_count = layout::hull_points(points.len())?;
        if !(4..=ffi::B3_MAX_HULL_VERTICES as i32).contains(&max_vertex_count) {
            return Err(validation::invalid(
                "hull.max_vertex_count",
                InvalidValueReason::OutOfRange,
            ));
        }
        validate_quick_hull(points)?;
        Self::from_native(|| unsafe {
            ffi::b3CreateHull(points.as_ptr().cast(), point_count, max_vertex_count)
        })
    }

    /// Creates a cylinder hull.
    pub fn cylinder(height: f32, radius: f32, y_offset: f32, sides: i32) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        validate_hull_dimension("hull.cylinder.height", height)?;
        validate_hull_dimension("hull.cylinder.radius", radius)?;
        validation::finite("hull.cylinder.y_offset", y_offset)?;
        if !(3..=32).contains(&sides) {
            return Err(validation::invalid(
                "hull.cylinder.sides",
                InvalidValueReason::OutOfRange,
            ));
        }
        Self::frustum(height, radius, radius, y_offset, sides)
    }

    /// Creates a cone or truncated cone hull.
    pub fn cone(height: f32, radius1: f32, radius2: f32, slices: i32) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        validate_hull_dimension("hull.cone.height", height)?;
        validate_hull_dimension("hull.cone.radius1", radius1)?;
        validate_hull_dimension("hull.cone.radius2", radius2)?;
        if !(4..=32).contains(&slices) {
            return Err(validation::invalid(
                "hull.cone.slices",
                InvalidValueReason::OutOfRange,
            ));
        }
        Self::frustum(height, radius1, radius2, 0.0, slices)
    }

    // The native convenience constructors dereference the result of b3CreateHull
    // even when the caps collapse or the hull builder discards vertices.
    fn frustum(height: f32, bottom: f32, top: f32, offset: f32, sides: i32) -> Result<Self> {
        let cap = offset + height;
        let separation = cap - offset;
        // The centroid must also have a representable interior y coordinate.
        let midpoint = offset + 0.5 * separation;
        let diameter = 2.0 * bottom.max(top);
        if !separation.is_finite()
            || separation <= 0.0
            || midpoint <= offset
            || midpoint >= cap
            || !(diameter * diameter + separation * separation).is_finite()
        {
            return Err(validation::invalid(
                "hull.dimensions",
                InvalidValueReason::OutOfRange,
            ));
        }
        let count = 2 * sides;
        let mut points = [Vec3::ZERO; 64];
        let points = &mut points[..count as usize];
        {
            let _call = crate::Foundation::enter_transient_call()?;
            let step = std::f32::consts::TAU / sides as f32;
            let mut angle = 0.0;
            for pair in points.as_chunks_mut::<2>().0 {
                let cs = unsafe { ffi::b3ComputeCosSin(angle) };
                pair[0] = Vec3::new(bottom * cs.cosine, offset, bottom * cs.sine);
                pair[1] = Vec3::new(top * cs.cosine, cap, top * cs.sine);
                angle += step;
            }
        }
        let hull = Self::from_points(points, count)?;
        let data = hull.as_hull_data();
        if data.vertexCount != count || data.edgeCount != 6 * sides || data.faceCount != sides + 2 {
            return Err(Error::NativeFailure);
        }
        Ok(hull)
    }

    /// Creates an irregular rock-like convex hull.
    pub fn rock(radius: f32) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        validate_hull_dimension("hull.rock.radius", radius)?;
        Self::from_native(|| unsafe { ffi::b3CreateRock(radius) })
    }

    /// Clones this hull into a new owned Box3D allocation.
    pub fn try_clone(&self) -> Result<Self> {
        Self::from_native(|| unsafe { ffi::b3CloneHull(self.as_ptr()) })
    }

    /// Clones this hull with a transform and a scale accepted by [`validate_mesh_scale`].
    pub fn clone_transformed(&self, transform: Transform, scale: impl Into<Vec3>) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        let scale = scale.into();
        super::validate_transformed_hull(self, transform, scale)?;
        Self::from_native(|| unsafe {
            ffi::b3CloneAndTransformHull(self.as_ptr(), transform.into_raw(), scale.into_raw())
        })
    }

    #[inline]
    /// Returns the raw Box3D hull data.
    pub fn as_hull_data(&self) -> &ffi::b3HullData {
        unsafe { self.inner().raw.as_ref() }
    }

    #[inline]
    pub(crate) fn as_ptr(&self) -> *const ffi::b3HullData {
        self.inner().raw.as_ptr()
    }

    fn from_native(create: impl FnOnce() -> *mut ffi::b3HullData) -> Result<Self> {
        let (raw, foundation_lease) = create_native_owner(create)?;
        let hull = Self {
            inner: Some(HullInner {
                raw,
                _foundation_lease: foundation_lease,
                _not_send_sync: PhantomData,
            }),
        };
        // Take ownership before checking the cooked data so rejection also
        // frees allocations returned by externally linked Box3D builds.
        hull.validate_geometry()
            .map_err(|_| validation::invalid("hull.geometry", InvalidValueReason::OutOfRange))?;
        Ok(hull)
    }

    fn validate_geometry(&self) -> Result<()> {
        let data = self.as_hull_data();
        validation::positive("hull.volume", data.volume)?;
        validation::positive("hull.surface_area", data.surfaceArea)?;
        validation::positive("hull.inner_radius", data.innerRadius)?;
        validation::vec3("hull.center", Vec3::from_raw(data.center))?;
        validation::matrix3(
            "hull.central_inertia",
            Matrix3::from_raw(data.centralInertia),
        )?;
        validation::vec3(
            "hull.aabb.lower_bound",
            Vec3::from_raw(data.aabb.lowerBound),
        )?;
        validation::vec3(
            "hull.aabb.upper_bound",
            Vec3::from_raw(data.aabb.upperBound),
        )
    }

    fn inner(&self) -> &HullInner {
        self.inner
            .as_ref()
            .expect("live hull always owns its complete inner")
    }
}

/// Mirror b3CloneAndTransformHull's f32 rounding before it asserts on a collapsed face.
pub(crate) fn validate_transformed_hull(
    hull: &Hull,
    transform: Transform,
    scale: Vec3,
) -> Result<()> {
    validation::transform("transform", transform)?;
    validate_mesh_scale(scale)?;

    // These inline Box3D accessors are absent from bindgen. Only owned,
    // native-cooked hulls reach here. Each offset points into the same live
    // allocation and the length is the corresponding native element count.
    let data = hull.as_hull_data();
    let base = hull.as_ptr();
    let (points, edges, faces) = unsafe {
        (
            std::slice::from_raw_parts(
                base.byte_add(data.pointOffset as usize)
                    .cast::<ffi::b3Vec3>(),
                data.vertexCount as usize,
            ),
            std::slice::from_raw_parts(
                base.byte_add(data.edgeOffset as usize)
                    .cast::<ffi::b3HullHalfEdge>(),
                data.edgeCount as usize,
            ),
            std::slice::from_raw_parts(
                base.byte_add(data.faceOffset as usize)
                    .cast::<ffi::b3HullFace>(),
                data.faceCount as usize,
            ),
        )
    };

    // b3MakeMatrixFromQuat followed by b3MulMV, in the same operation order.
    let Vec3 { x, y, z } = transform.q.v;
    let w = transform.q.s;
    let rows = [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ];
    let mut transformed = [Vec3::ZERO; ffi::B3_MAX_HULL_VERTICES as usize];
    for (i, p) in points.iter().enumerate() {
        let (x, y, z) = (p.x * scale.x, p.y * scale.y, p.z * scale.z);
        let [rx, ry, rz] = rows.map(|[a, b, c]| a * x + b * y + c * z);
        let t = transform.p;
        transformed[i] = Vec3::new(rx + t.x, ry + t.y, rz + t.z);
        validation::vec3("hull.transformed_point", transformed[i])?;
    }

    // A reflection swaps each edge's endpoints and reverses each face ring.
    let reflected = scale.x * scale.y * scale.z < 0.0;
    let mut previous = [0u8; 2 * ffi::B3_MAX_HULL_EDGES as usize];
    if reflected {
        for (i, edge) in edges.iter().enumerate() {
            previous[edge.next as usize] = i as u8;
        }
    }
    let endpoints = |edge: &ffi::b3HullHalfEdge| {
        let a = transformed[edge.origin as usize];
        let b = transformed[edges[edge.twin as usize].origin as usize];
        if reflected { (b, a) } else { (a, b) }
    };
    let mut planes = [(Vec3::ZERO, 0.0); ffi::B3_MAX_HULL_FACES as usize];
    let mut volume = 0.0;
    let mut moment = Vec3::ZERO;
    let reference = transformed[0];
    for (face, plane) in faces.iter().zip(&mut planes) {
        let mut index = face.edge;
        let origin = endpoints(&edges[index as usize]).0;
        let first = origin.minus(reference);
        let mut count = 0;
        let mut centroid = Vec3::ZERO;
        let mut n = Vec3::ZERO;
        loop {
            let edge = &edges[index as usize];
            let (start, end) = endpoints(edge);
            let (a, b) = (start.minus(origin), end.minus(origin));
            centroid = centroid.plus(a);
            count += 1;
            n.x += (a.y - b.y) * (a.z + b.z);
            n.y += (a.z - b.z) * (a.x + b.x);
            n.z += (a.x - b.x) * (a.y + b.y);
            index = if reflected {
                previous[index as usize]
            } else {
                edge.next
            };
            if index == face.edge {
                break;
            }
            if count > 1 {
                let second = start.minus(reference);
                let third = end.minus(reference);
                let determinant = vec3_dot(first, vec3_cross(second, third));
                volume += determinant;
                moment = moment.plus(first.plus(second.plus(third)).scaled(determinant));
            }
        }
        let area = vec3_dot(n, n).sqrt();
        validation::positive("hull.face_area", area)?;
        let normal = n.scaled(area.recip());
        let centroid = centroid.scaled(1.0 / count as f32).plus(origin);
        *plane = (normal, vec3_dot(normal, centroid));
    }
    validation::positive("hull.volume", volume)?;
    let center = moment.scaled(0.25 / volume).plus(reference);
    validation::vec3("hull.center", center)?;
    for &(normal, offset) in &planes[..faces.len()] {
        validation::positive("hull.center_separation", offset - vec3_dot(normal, center))?;
    }
    Ok(())
}

impl Drop for Hull {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.take() {
            cleanup_local_owner(inner, HullInner::destroy);
        }
    }
}

#[derive(Copy, Clone, Debug)]
/// Borrowed view of hull data owned by another Box3D shape resource.
///
/// This type does not own native storage. It is tied to the `World` or
/// `Compound` borrow that produced it and becomes invalid if the owning shape,
/// compound, or resource-backed geometry is destroyed or replaced.
pub struct ShapeHull<'a> {
    raw: &'a ffi::b3HullData,
}

impl<'a> ShapeHull<'a> {
    #[inline]
    pub(crate) const fn from_raw(raw: &'a ffi::b3HullData) -> Self {
        Self { raw }
    }

    #[inline]
    /// Returns the native byte count of the hull data.
    pub const fn byte_count(&self) -> i32 {
        self.raw.byteCount
    }

    #[inline]
    /// Returns Box3D's stable hash for the hull data.
    pub const fn hash(&self) -> u64 {
        self.raw.hash
    }

    #[inline]
    /// Returns the hull's local-space AABB.
    pub const fn aabb(&self) -> Aabb {
        Aabb::from_raw(self.raw.aabb)
    }

    #[inline]
    /// Returns the hull surface area.
    pub const fn surface_area(&self) -> f32 {
        self.raw.surfaceArea
    }

    #[inline]
    /// Returns the hull volume.
    pub const fn volume(&self) -> f32 {
        self.raw.volume
    }

    #[inline]
    /// Returns the hull inner radius.
    pub const fn inner_radius(&self) -> f32 {
        self.raw.innerRadius
    }

    #[inline]
    /// Returns the hull center of mass.
    pub const fn center(&self) -> Vec3 {
        Vec3::from_raw(self.raw.center)
    }

    #[inline]
    /// Returns the number of hull vertices.
    pub const fn vertex_count(&self) -> i32 {
        self.raw.vertexCount
    }

    #[inline]
    /// Returns the number of hull half-edges.
    pub const fn edge_count(&self) -> i32 {
        self.raw.edgeCount
    }

    #[inline]
    /// Returns the number of hull faces.
    pub const fn face_count(&self) -> i32 {
        self.raw.faceCount
    }
}

#[test]
fn owned_hull_rejects_nonfinite_inertia_from_native_constructor() -> Result<()> {
    crate::Foundation::initialize_default()?;
    let source = Hull::from_points([Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z], 4)?;
    // Simulate an external library returning a non-null, malformed hull.
    // Only the new allocation is modified, before ownership passes to Hull.
    let result = Hull::from_native(|| unsafe {
        let raw = ffi::b3CloneHull(source.as_ptr());
        if let Some(data) = raw.as_mut() {
            data.centralInertia.cz.y = f32::INFINITY;
        }
        raw
    });
    assert_eq!(
        result.unwrap_err(),
        validation::invalid("hull.geometry", InvalidValueReason::OutOfRange)
    );
    Ok(())
}
