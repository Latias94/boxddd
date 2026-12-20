use super::validate_mesh_scale;
use super::{cleanup_local_owner, create_native_owner};
use crate::core::foundation::OrdinaryLease;
use crate::core::{callback_state, validation};
use crate::error::{Error, InvalidValueReason, Result};
use crate::types::{Aabb, Transform, Vec3};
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

impl Hull {
    /// Builds a convex hull from points with an upper bound on generated vertices.
    pub fn from_points(points: impl AsRef<[Vec3]>, max_vertex_count: i32) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        let points = points.as_ref();
        let point_count = validation::count_i32("hull.points", points.len())?;
        if points.len() < 4 {
            return Err(validation::invalid(
                "hull.points",
                InvalidValueReason::OutOfRange,
            ));
        }
        if max_vertex_count <= 0 {
            return Err(validation::invalid(
                "hull.max_vertex_count",
                InvalidValueReason::OutOfRange,
            ));
        }
        for point in points {
            validation::vec3("hull.points", *point)?;
        }
        Self::from_native(|| unsafe {
            ffi::b3CreateHull(points.as_ptr().cast(), point_count, max_vertex_count)
        })
    }

    /// Creates a cylinder hull.
    pub fn cylinder(height: f32, radius: f32, y_offset: f32, sides: i32) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        validation::positive("hull.cylinder.height", height)?;
        validation::positive("hull.cylinder.radius", radius)?;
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
        validation::positive("hull.cone.height", height)?;
        validation::positive("hull.cone.radius1", radius1)?;
        validation::positive("hull.cone.radius2", radius2)?;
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
        let hull = Self::from_native(|| {
            let mut points = [Vec3::ZERO; 64];
            let step = std::f32::consts::TAU / sides as f32;
            let mut angle = 0.0;
            for pair in points[..count as usize].as_chunks_mut::<2>().0 {
                let cs = unsafe { ffi::b3ComputeCosSin(angle) };
                pair[0] = Vec3::new(bottom * cs.cosine, offset, bottom * cs.sine);
                pair[1] = Vec3::new(top * cs.cosine, cap, top * cs.sine);
                angle += step;
            }
            unsafe { ffi::b3CreateHull(points.as_ptr().cast(), count, count) }
        })?;
        let data = hull.as_hull_data();
        if data.vertexCount != count || data.edgeCount != 6 * sides || data.faceCount != sides + 2 {
            return Err(Error::NativeFailure);
        }
        Ok(hull)
    }

    /// Creates an irregular rock-like convex hull.
    pub fn rock(radius: f32) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        validation::positive("hull.rock.radius", radius)?;
        Self::from_native(|| unsafe { ffi::b3CreateRock(radius) })
    }

    /// Clones this hull into a new owned Box3D allocation.
    pub fn try_clone(&self) -> Result<Self> {
        Self::from_native(|| unsafe { ffi::b3CloneHull(self.as_ptr()) })
    }

    /// Clones this hull with a transform and a scale accepted by [`validate_mesh_scale`].
    pub fn clone_transformed(&self, transform: Transform, scale: impl Into<Vec3>) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        let transform = transform.validate()?;
        let scale = validate_mesh_scale(scale.into())?;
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
        create_native_owner(create)
            .map(|(raw, foundation_lease)| HullInner {
                raw,
                _foundation_lease: foundation_lease,
                _not_send_sync: PhantomData,
            })
            .map(|inner| Self { inner: Some(inner) })
    }

    fn inner(&self) -> &HullInner {
        self.inner
            .as_ref()
            .expect("live hull always owns its complete inner")
    }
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
