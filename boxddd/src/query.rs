use crate::collision::{ShapeCastInput, ShapeProxy};
use crate::core::callback_state::LocalCallbackState;
use crate::core::{callback_state, validation};
use crate::error::{Error, Result};
use crate::shapes::Capsule;
use crate::types::{Aabb, Plane, Pos, ShapeId, Vec3};
use crate::world::World;
use boxddd_sys::ffi;

/// Broad-phase traversal statistics returned by Box3D queries.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TreeStats {
    /// Number of broad-phase tree nodes visited.
    pub node_visits: i32,
    /// Number of broad-phase tree leaves visited.
    pub leaf_visits: i32,
}

impl TreeStats {
    /// Converts raw Box3D data into the safe value type.
    #[inline]
    pub const fn from_raw(raw: ffi::b3TreeStats) -> Self {
        Self {
            node_visits: raw.nodeVisits,
            leaf_visits: raw.leafVisits,
        }
    }
}

/// Collision filter applied to world queries and casts.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct QueryFilter {
    /// Category bits assigned to the query.
    pub category_bits: u64,
    /// Mask bits used to accept candidate shapes.
    pub mask_bits: u64,
    /// User-defined query identifier recorded by Box3D replay.
    pub id: u64,
}

impl QueryFilter {
    /// Creates a new value with default settings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the category bits assigned to the query.
    pub fn category_bits(mut self, category_bits: u64) -> Self {
        self.category_bits = category_bits;
        self
    }

    /// Sets the mask bits used to accept candidate shapes.
    pub fn mask_bits(mut self, mask_bits: u64) -> Self {
        self.mask_bits = mask_bits;
        self
    }

    /// Sets the user-defined query id used by recording and replay diagnostics.
    pub fn id(mut self, id: u64) -> Self {
        self.id = id;
        self
    }

    #[inline]
    pub(crate) fn raw(self) -> ffi::b3QueryFilter {
        ffi::b3QueryFilter {
            categoryBits: self.category_bits,
            maskBits: self.mask_bits,
            id: self.id,
            name: std::ptr::null(),
        }
    }
}

impl Default for QueryFilter {
    fn default() -> Self {
        Self {
            category_bits: u64::MAX,
            mask_bits: u64::MAX,
            id: 0,
        }
    }
}

/// Shape reported by an overlap query.
///
/// The id is an owned, owner-scoped value rather than a borrow from Box3D. It may be retained after
/// the query, but becomes stale if the shape is later destroyed.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct QueryHit {
    /// Shape that overlapped the query volume.
    pub shape_id: ShapeId,
}

/// Hit reported by a ray or shape cast callback.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RayHit {
    /// Shape hit by the cast.
    pub shape_id: ShapeId,
    /// World-space point of initial intersection.
    pub point: Pos,
    /// Surface normal at the intersection point.
    pub normal: Vec3,
    /// Fraction along the cast translation at the intersection point.
    pub fraction: f32,
    /// Shape or triangle material id reported by Box3D.
    pub user_material_id: u64,
    /// Triangle index for mesh or height-field hits, or `-1` otherwise.
    pub triangle_index: i32,
    /// Child shape index for compound hits, or `-1` otherwise.
    pub child_index: i32,
}

/// Closest hit reported by [`World::cast_ray_closest`].
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RayClosestHit {
    /// Shape hit by the ray.
    pub shape_id: ShapeId,
    /// World-space point of initial intersection.
    pub point: Pos,
    /// Surface normal at the intersection point.
    pub normal: Vec3,
    /// Fraction along the ray translation at the intersection point.
    pub fraction: f32,
    /// Shape or triangle material id reported by Box3D.
    pub user_material_id: u64,
    /// Triangle index for mesh or height-field hits, or `-1` otherwise.
    pub triangle_index: i32,
    /// Child shape index for compound hits, or `-1` otherwise.
    pub child_index: i32,
    /// Number of broad-phase tree nodes visited.
    pub node_visits: i32,
    /// Number of broad-phase tree leaves visited.
    pub leaf_visits: i32,
}

/// Closest point result for a body-scoped query.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct BodyClosestPoint {
    /// Closest world-space point on the body.
    pub point: Vec3,
    /// Distance from the query point to the body.
    pub distance: f32,
}

/// Hit reported by a body-scoped cast.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct BodyCastHit {
    /// Shape on the body hit by the cast.
    pub shape_id: ShapeId,
    /// World-space point of initial intersection.
    pub point: Pos,
    /// Surface normal at the intersection point.
    pub normal: Vec3,
    /// Fraction along the cast translation at the intersection point.
    pub fraction: f32,
    /// Shape or triangle material id reported by Box3D.
    pub user_material_id: u64,
    /// Triangle index for mesh or height-field hits, or `-1` otherwise.
    pub triangle_index: i32,
    /// Narrow-phase iteration count reported by Box3D.
    pub iterations: i32,
}

impl BodyCastHit {
    #[inline]
    pub(crate) fn from_raw(raw: ffi::b3BodyCastResult, shape_id: ShapeId) -> Option<Self> {
        raw.hit.then(|| Self {
            shape_id,
            point: Pos::from_raw(raw.point),
            normal: Vec3::from_raw(raw.normal),
            fraction: raw.fraction,
            user_material_id: raw.userMaterialId,
            triangle_index: raw.triangleIndex,
            iterations: raw.iterations,
        })
    }
}

/// Result returned by a ray cast against a single shape.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ShapeRayHit {
    /// World-space point of initial intersection.
    pub point: Pos,
    /// Surface normal at the intersection point.
    pub normal: Vec3,
    /// Fraction along the cast translation at the intersection point.
    pub fraction: f32,
    /// Triangle index for mesh or height-field hits, or `-1` otherwise.
    pub triangle_index: i32,
    /// Child shape index for compound hits, or `-1` otherwise.
    pub child_index: i32,
    /// Material slot index reported by the hit, when applicable.
    pub material_index: i32,
    /// Narrow-phase iteration count reported by Box3D.
    pub iterations: i32,
}

impl ShapeRayHit {
    #[inline]
    pub(crate) fn from_raw(raw: ffi::b3WorldCastOutput) -> Option<Self> {
        raw.hit.then(|| Self {
            point: Pos::from_raw(raw.point),
            normal: Vec3::from_raw(raw.normal),
            fraction: raw.fraction,
            triangle_index: raw.triangleIndex,
            child_index: raw.childIndex,
            material_index: raw.materialIndex,
            iterations: raw.iterations,
        })
    }
}

/// Contact plane gathered for a capsule character mover.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct MoverPlane {
    /// Shape that produced the plane.
    pub shape_id: ShapeId,
    /// Plane that constrains the mover, expressed relative to the query origin.
    pub plane: Plane,
    /// Contact point expressed relative to the query origin.
    pub point: Vec3,
}

impl MoverPlane {
    #[inline]
    pub(crate) fn from_raw(shape_id: ShapeId, raw: ffi::b3PlaneResult) -> Self {
        Self {
            shape_id,
            plane: Plane::from_raw(raw.plane),
            point: Vec3::from_raw(raw.point),
        }
    }
}

impl World {
    fn validate_world_query_origin(&self, origin: Pos) -> Result<Pos> {
        let origin = origin.validate()?;
        let bounds = self.bounds()?;
        for corner in [bounds.lower_bound, bounds.upper_bound] {
            let offset =
                validation::relative_position("world.query_origin", corner.into(), origin)?;
            validation::rotatable_vec3("world.query_origin", offset)?;
        }
        Ok(origin)
    }

    /// Collects every broad-phase candidate whose bounds overlap the world-space `aabb`.
    ///
    /// Results are copied into owned values in Box3D traversal order, which is unspecified. See
    /// [`Self::visit_overlap_aabb`] for traversal and platform semantics.
    pub fn overlap_aabb(&self, aabb: Aabb, filter: QueryFilter) -> Result<Vec<QueryHit>> {
        let mut out = Vec::new();
        self.overlap_aabb_into(aabb, filter, &mut out)?;
        Ok(out)
    }
    /// Searches only the static broad-phase tree.
    pub fn overlap_aabb_static(&self, aabb: Aabb, filter: QueryFilter) -> Result<Vec<QueryHit>> {
        let mut out = Vec::new();
        self.visit_overlap_aabb_filtered(
            aabb,
            filter,
            |shape_id| {
                out.push(QueryHit { shape_id });
                true
            },
            true,
        )?;
        Ok(out)
    }

    /// Replaces `out` on success, preserving its previous contents on failure.
    pub fn overlap_aabb_into(
        &self,
        aabb: Aabb,
        filter: QueryFilter,
        out: &mut Vec<QueryHit>,
    ) -> Result<TreeStats> {
        callback_state::check_not_in_callback()?;
        crate::core::ffi_vec::replace_by_appending(out, |out| {
            self.visit_overlap_aabb(aabb, filter, |shape_id| {
                out.push(QueryHit { shape_id });
                true
            })
        })
    }

    /// Visits broad-phase candidates whose bounds overlap the world-space `aabb`.
    ///
    /// Returning `false` from `visitor` terminates traversal early. Box3D may
    /// visit shapes in any order. The visitor is called synchronously and is
    /// never retained. It runs inside a Box3D callback context, so safe APIs
    /// called reentrantly return [`Error::InCallback`]. On unwind-capable
    /// targets, a visitor panic stops traversal and is returned as
    /// [`Error::CallbackPanicked`]; `panic=abort` targets cannot contain it.
    ///
    pub fn visit_overlap_aabb<F>(
        &self,
        aabb: Aabb,
        filter: QueryFilter,
        visitor: F,
    ) -> Result<TreeStats>
    where
        F: FnMut(ShapeId) -> bool,
    {
        self.visit_overlap_aabb_filtered(aabb, filter, visitor, false)
    }
    fn visit_overlap_aabb_filtered<F>(
        &self,
        aabb: Aabb,
        filter: QueryFilter,
        visitor: F,
        static_only: bool,
    ) -> Result<TreeStats>
    where
        F: FnMut(ShapeId) -> bool,
    {
        callback_state::check_not_in_callback()?;
        let owner_call_frame = callback_state::OwnerCallFrame::enter();
        let result = (move || {
            aabb.validate()?;
            let mut ctx = OverlapContext {
                stopped: false,
                world: self,
                visitor,
                state: LocalCallbackState::new(),
            };
            let _call = self.enter_world_call()?;
            let stats = unsafe {
                (if static_only {
                    ffi::b3World_OverlapAABB_Static
                } else {
                    ffi::b3World_OverlapAABB
                })(
                    self.raw(),
                    aabb.into_raw(),
                    filter.raw(),
                    Some(overlap_trampoline::<F>),
                    (&mut ctx as *mut OverlapContext<_>).cast(),
                )
            };
            ctx.state.drain()?;
            Ok(TreeStats::from_raw(stats))
        })();
        drop(owner_call_frame);
        result
    }

    /// Collects shapes overlapping `proxy` placed at the world-space `origin`.
    ///
    /// Proxy points are relative to `origin`, which preserves precision far from the world origin.
    /// Results are owned and have unspecified traversal order. See [`Self::visit_overlap_shape`]
    /// for callback and platform semantics.
    pub fn overlap_shape(
        &self,
        origin: impl Into<Pos>,
        proxy: &ShapeProxy,
        filter: QueryFilter,
    ) -> Result<Vec<QueryHit>> {
        let mut out = Vec::new();
        self.overlap_shape_into(origin, proxy, filter, &mut out)?;
        Ok(out)
    }
    /// Searches only the static broad-phase tree.
    pub fn overlap_shape_static(
        &self,
        origin: impl Into<Pos>,
        proxy: &ShapeProxy,
        filter: QueryFilter,
    ) -> Result<Vec<QueryHit>> {
        let mut out = Vec::new();
        self.visit_overlap_shape_filtered(
            origin,
            proxy,
            filter,
            |shape_id| {
                out.push(QueryHit { shape_id });
                true
            },
            true,
        )?;
        Ok(out)
    }

    /// Replaces `out` on success, preserving its previous contents on failure.
    pub fn overlap_shape_into(
        &self,
        origin: impl Into<Pos>,
        proxy: &ShapeProxy,
        filter: QueryFilter,
        out: &mut Vec<QueryHit>,
    ) -> Result<TreeStats> {
        callback_state::check_not_in_callback()?;
        crate::core::ffi_vec::replace_by_appending(out, |out| {
            self.visit_overlap_shape(origin, proxy, filter, |shape_id| {
                out.push(QueryHit { shape_id });
                true
            })
        })
    }

    /// Visits shapes overlapping `proxy` placed at the world-space `origin`.
    ///
    /// Proxy points are relative to `origin`, which preserves precision far from the world origin.
    /// Returning `false` from `visitor` terminates traversal early. Box3D may
    /// visit shapes in any order. The visitor is synchronous and is never
    /// retained. Safe APIs called from it return [`Error::InCallback`]. On
    /// unwind-capable targets, a panic stops traversal and is returned as
    /// [`Error::CallbackPanicked`]; `panic=abort` targets cannot contain it.
    ///
    pub fn visit_overlap_shape<F>(
        &self,
        origin: impl Into<Pos>,
        proxy: &ShapeProxy,
        filter: QueryFilter,
        visitor: F,
    ) -> Result<TreeStats>
    where
        F: FnMut(ShapeId) -> bool,
    {
        self.visit_overlap_shape_filtered(origin, proxy, filter, visitor, false)
    }
    fn visit_overlap_shape_filtered<F>(
        &self,
        origin: impl Into<Pos>,
        proxy: &ShapeProxy,
        filter: QueryFilter,
        visitor: F,
        static_only: bool,
    ) -> Result<TreeStats>
    where
        F: FnMut(ShapeId) -> bool,
    {
        callback_state::check_not_in_callback()?;
        let owner_call_frame = callback_state::OwnerCallFrame::enter();
        let result = (move || {
            let origin = origin.into().validate()?;
            let raw_proxy = proxy.raw();
            let mut ctx = OverlapContext {
                stopped: false,
                world: self,
                visitor,
                state: LocalCallbackState::new(),
            };
            let _call = self.enter_world_call()?;
            let stats = unsafe {
                (if static_only {
                    ffi::b3World_OverlapShape_Static
                } else {
                    ffi::b3World_OverlapShape
                })(
                    self.raw(),
                    origin.into_raw(),
                    &raw_proxy,
                    filter.raw(),
                    Some(overlap_trampoline::<F>),
                    (&mut ctx as *mut OverlapContext<_>).cast(),
                )
            };
            ctx.state.drain()?;
            Ok(TreeStats::from_raw(stats))
        })();
        drop(owner_call_frame);
        result
    }

    /// Collects hits from a ray cast through the world.
    ///
    /// `origin` is a world position and `translation` is the displacement from the ray start to its
    /// end. Hit points are world positions. Results are owned and follow Box3D's unspecified
    /// traversal order. See [`Self::visit_cast_ray`] for callback and platform semantics.
    pub fn cast_ray(
        &self,
        origin: impl Into<Pos>,
        translation: impl Into<Vec3>,
        filter: QueryFilter,
    ) -> Result<Vec<RayHit>> {
        let mut out = Vec::new();
        self.cast_ray_into(origin, translation, filter, &mut out)?;
        Ok(out)
    }
    /// Searches only the static broad-phase tree.
    pub fn cast_ray_static(
        &self,
        origin: impl Into<Pos>,
        translation: impl Into<Vec3>,
        filter: QueryFilter,
    ) -> Result<Vec<RayHit>> {
        let mut out = Vec::new();
        self.visit_cast_ray_static(origin, translation, filter, |hit| {
            out.push(hit);
            1.0
        })?;
        Ok(out)
    }

    /// Replaces `out` on success, preserving its previous contents on failure.
    pub fn cast_ray_into(
        &self,
        origin: impl Into<Pos>,
        translation: impl Into<Vec3>,
        filter: QueryFilter,
        out: &mut Vec<RayHit>,
    ) -> Result<TreeStats> {
        callback_state::check_not_in_callback()?;
        crate::core::ffi_vec::replace_by_appending(out, |out| {
            self.visit_cast_ray(origin, translation, filter, |hit| {
                out.push(hit);
                1.0
            })
        })
    }

    /// Visits hits from a ray cast through the world.
    ///
    /// `origin` is a world position, `translation` is the displacement to the ray end, and reported
    /// hit points are world positions.
    ///
    /// The callback follows Box3D ray-cast semantics: return `-1.0` to ignore
    /// the hit and continue, `0.0` to terminate, the hit fraction to clip the
    /// ray for closest-hit behavior, or `1.0` to continue without clipping.
    /// A later return cannot widen an earlier clip, even across broad-phase trees.
    /// Non-finite returns terminate the cast. Fractions above `1.0` are invalid.
    ///
    /// Box3D may visit shapes in any order. The visitor is synchronous and is
    /// never retained. Safe APIs called from it return [`Error::InCallback`].
    /// On unwind-capable targets, a panic terminates the cast and is returned
    /// as [`Error::CallbackPanicked`]; `panic=abort` targets cannot contain it.
    ///
    pub fn visit_cast_ray<F>(
        &self,
        origin: impl Into<Pos>,
        translation: impl Into<Vec3>,
        filter: QueryFilter,
        visitor: F,
    ) -> Result<TreeStats>
    where
        F: FnMut(RayHit) -> f32,
    {
        self.visit_cast_ray_filtered(origin, translation, filter, visitor, false)
    }
    /// Visits ray hits from the static broad-phase tree only.
    pub fn visit_cast_ray_static<F>(
        &self,
        origin: impl Into<Pos>,
        translation: impl Into<Vec3>,
        filter: QueryFilter,
        visitor: F,
    ) -> Result<TreeStats>
    where
        F: FnMut(RayHit) -> f32,
    {
        self.visit_cast_ray_filtered(origin, translation, filter, visitor, true)
    }

    fn visit_cast_ray_filtered<F>(
        &self,
        origin: impl Into<Pos>,
        translation: impl Into<Vec3>,
        filter: QueryFilter,
        visitor: F,
        static_only: bool,
    ) -> Result<TreeStats>
    where
        F: FnMut(RayHit) -> f32,
    {
        callback_state::check_not_in_callback()?;
        validation::ray_max_fraction("world.cast_ray.max_fraction", 1.0)?;
        let owner_call_frame = callback_state::OwnerCallFrame::enter();
        let result = (move || {
            let origin = self.validate_world_query_origin(origin.into())?;
            let translation =
                validation::rotatable_vec3("world.cast_ray.translation", translation.into())?;
            let mut ctx = CastContext {
                world: self,
                min_fraction: 1.0,
                visitor,
                state: LocalCallbackState::new(),
            };
            let _call = self.enter_world_call()?;
            let stats = unsafe {
                (if static_only {
                    ffi::b3World_CastRay_Static
                } else {
                    ffi::b3World_CastRay
                })(
                    self.raw(),
                    origin.into_raw(),
                    translation.into_raw(),
                    filter.raw(),
                    Some(cast_trampoline::<F>),
                    (&mut ctx as *mut CastContext<_>).cast(),
                )
            };
            ctx.state.drain()?;
            Ok(TreeStats::from_raw(stats))
        })();
        drop(owner_call_frame);
        result
    }

    /// Returns the closest hit from a ray cast through the world.
    ///
    /// This is the Box3D convenience path for closest-hit queries. It does not provide a callback
    /// for custom per-hit filtering and ignores shapes initially overlapping the ray origin.
    /// `origin` and the returned hit point are world positions; `translation` is the displacement
    /// to the ray end. The returned value owns its data.
    pub fn cast_ray_closest(
        &self,
        origin: impl Into<Pos>,
        translation: impl Into<Vec3>,
        filter: QueryFilter,
    ) -> Result<Option<RayClosestHit>> {
        callback_state::check_not_in_callback()?;
        validation::ray_max_fraction("world.cast_ray.max_fraction", 1.0)?;
        let origin = self.validate_world_query_origin(origin.into())?;
        let translation =
            validation::rotatable_vec3("world.cast_ray.translation", translation.into())?;
        let _call = self.enter_world_call()?;
        let raw = unsafe {
            ffi::b3World_CastRayClosest(
                self.raw(),
                origin.into_raw(),
                translation.into_raw(),
                filter.raw(),
            )
        };
        if raw.hit {
            Ok(Some(RayClosestHit {
                shape_id: self.state().storage.resolve_shape(raw.shapeId)?,
                point: Pos::from_raw(raw.point),
                normal: Vec3::from_raw(raw.normal),
                fraction: raw.fraction,
                user_material_id: raw.userMaterialId,
                triangle_index: raw.triangleIndex,
                child_index: raw.childIndex,
                node_visits: raw.nodeVisits,
                leaf_visits: raw.leafVisits,
            }))
        } else {
            Ok(None)
        }
    }

    /// Collects hits from sweeping a shape proxy through the world.
    ///
    /// The input proxy is relative to the world-space `origin`; reported hit points are world
    /// positions. Results have unspecified traversal order. See [`Self::visit_cast_shape`] for
    /// callback and platform semantics.
    /// World casts require `max_fraction == 1.0` and `can_encroach == false`.
    pub fn cast_shape(
        &self,
        origin: impl Into<Pos>,
        input: ShapeCastInput,
        filter: QueryFilter,
    ) -> Result<Vec<RayHit>> {
        let mut out = Vec::new();
        self.cast_shape_into(origin, input, filter, &mut out)?;
        Ok(out)
    }
    /// Searches only the static broad-phase tree.
    /// World casts require `max_fraction == 1.0` and `can_encroach == false`.
    pub fn cast_shape_static(
        &self,
        origin: impl Into<Pos>,
        input: ShapeCastInput,
        filter: QueryFilter,
    ) -> Result<Vec<RayHit>> {
        let mut out = Vec::new();
        self.visit_cast_shape_static(origin, input, filter, |hit| {
            out.push(hit);
            1.0
        })?;
        Ok(out)
    }

    /// Replaces `out` on success, preserving its previous contents on failure.
    /// World casts require `max_fraction == 1.0` and `can_encroach == false`.
    pub fn cast_shape_into(
        &self,
        origin: impl Into<Pos>,
        input: ShapeCastInput,
        filter: QueryFilter,
        out: &mut Vec<RayHit>,
    ) -> Result<TreeStats> {
        callback_state::check_not_in_callback()?;
        crate::core::ffi_vec::replace_by_appending(out, |out| {
            self.visit_cast_shape(origin, input, filter, |hit| {
                out.push(hit);
                1.0
            })
        })
    }

    /// Visits hits from sweeping a shape proxy through the world.
    ///
    /// The input proxy is relative to the world-space `origin`, while reported hit points are world
    /// positions. This keeps the cast precise far from the world origin.
    ///
    /// The callback uses the same control return values as [`Self::visit_cast_ray`].
    /// Box3D may visit shapes in any order. The visitor is synchronous and is never retained; safe
    /// API reentry returns [`Error::InCallback`]. On unwind-capable targets, a panic stops the cast
    /// and is returned as [`Error::CallbackPanicked`]. `panic=abort` targets cannot contain a
    /// panic.
    ///
    /// World casts require `max_fraction == 1.0` and `can_encroach == false`.
    /// Use [`Self::body_cast_shape`] or standalone `shape_cast_*` functions for other settings.
    pub fn visit_cast_shape<F>(
        &self,
        origin: impl Into<Pos>,
        input: ShapeCastInput,
        filter: QueryFilter,
        visitor: F,
    ) -> Result<TreeStats>
    where
        F: FnMut(RayHit) -> f32,
    {
        self.visit_cast_shape_filtered(origin, input, filter, visitor, false)
    }

    /// Visits shape hits in the static broad-phase tree only.
    /// Input and callback rules match [`Self::visit_cast_shape`].
    pub fn visit_cast_shape_static<F>(
        &self,
        origin: impl Into<Pos>,
        input: ShapeCastInput,
        filter: QueryFilter,
        visitor: F,
    ) -> Result<TreeStats>
    where
        F: FnMut(RayHit) -> f32,
    {
        self.visit_cast_shape_filtered(origin, input, filter, visitor, true)
    }

    fn visit_cast_shape_filtered<F>(
        &self,
        origin: impl Into<Pos>,
        input: ShapeCastInput,
        filter: QueryFilter,
        visitor: F,
        static_only: bool,
    ) -> Result<TreeStats>
    where
        F: FnMut(RayHit) -> f32,
    {
        callback_state::check_not_in_callback()?;
        if input.can_encroach || input.max_fraction != 1.0 {
            return Err(Error::InvalidValue {
                context: "world.cast_shape",
                reason: crate::error::InvalidValueReason::InvalidCombination,
            });
        }
        let owner_call_frame = callback_state::OwnerCallFrame::enter();
        let result = (move || {
            let origin = self.validate_world_query_origin(origin.into())?;
            let input = input.validate()?;
            validation::rotatable_vec3("world.cast_shape.translation", input.translation)?;
            for &point in input.proxy.points() {
                validation::rotatable_vec3("world.cast_shape.point", point)?;
            }
            let raw_input = input.raw();
            let mut ctx = CastContext {
                world: self,
                min_fraction: 1.0,
                visitor,
                state: LocalCallbackState::new(),
            };
            let _call = self.enter_world_call()?;
            let stats = unsafe {
                (if static_only {
                    ffi::b3World_CastShape_Static
                } else {
                    ffi::b3World_CastShape
                })(
                    self.raw(),
                    origin.into_raw(),
                    &raw_input.proxy,
                    raw_input.translation,
                    filter.raw(),
                    Some(cast_trampoline::<F>),
                    (&mut ctx as *mut CastContext<_>).cast(),
                )
            };
            ctx.state.drain()?;
            Ok(TreeStats::from_raw(stats))
        })();
        drop(owner_call_frame);
        result
    }

    /// Casts a capsule-shaped character mover through the world.
    ///
    /// `origin` is a world position, while `mover` is expressed relative to it. `translation` is
    /// the desired displacement.
    ///
    /// Returns the safe travel fraction in `[0, 1]`. Use [`Self::collide_mover`] at the final
    /// position to gather contact planes; Box3D's mover cast is for swept motion, not contact
    /// inspection.
    pub fn cast_mover(
        &self,
        origin: impl Into<Pos>,
        mover: &Capsule,
        translation: impl Into<Vec3>,
        filter: QueryFilter,
    ) -> Result<f32> {
        callback_state::check_not_in_callback()?;
        let origin = self.validate_world_query_origin(origin.into())?;
        let translation =
            validation::rotatable_vec3("world.cast_mover.translation", translation.into())?;
        mover.validate()?;
        let _call = self.enter_world_call()?;
        Ok(unsafe {
            ffi::b3World_CastMover(
                self.raw(),
                origin.into_raw(),
                mover.raw(),
                translation.into_raw(),
                filter.raw(),
                None,
                std::ptr::null_mut(),
            )
        })
    }

    /// Collects contact planes for a capsule mover at the world-space `origin`.
    ///
    /// The mover and returned plane geometry are expressed relative to `origin`. See
    /// [`Self::visit_collide_mover`] for callback and platform semantics.
    pub fn collide_mover(
        &self,
        origin: impl Into<Pos>,
        mover: &Capsule,
        filter: QueryFilter,
    ) -> Result<Vec<MoverPlane>> {
        let mut out = Vec::new();
        self.collide_mover_into(origin, mover, filter, &mut out)?;
        Ok(out)
    }

    /// Replaces `out` on success, preserving its previous contents on failure.
    pub fn collide_mover_into(
        &self,
        origin: impl Into<Pos>,
        mover: &Capsule,
        filter: QueryFilter,
        out: &mut Vec<MoverPlane>,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        crate::core::ffi_vec::replace_by_appending(out, |out| {
            self.visit_collide_mover(origin, mover, filter, |plane| {
                out.push(plane);
                true
            })
        })
    }

    /// Visits contact planes for a capsule mover at the world-space `origin`.
    ///
    /// The mover and returned plane geometry are expressed relative to `origin`. Returning `false`
    /// from `visitor` stops plane collection early. Box3D may report shapes and planes in any order.
    /// The visitor is synchronous and is never retained; safe API reentry returns
    /// [`Error::InCallback`]. On unwind-capable targets, a panic stops collection and is returned as
    /// [`Error::CallbackPanicked`]. `panic=abort` targets cannot contain a panic.
    ///
    pub fn visit_collide_mover<F>(
        &self,
        origin: impl Into<Pos>,
        mover: &Capsule,
        filter: QueryFilter,
        visitor: F,
    ) -> Result<()>
    where
        F: FnMut(MoverPlane) -> bool,
    {
        callback_state::check_not_in_callback()?;
        let owner_call_frame = callback_state::OwnerCallFrame::enter();
        let result = (move || {
            let origin = origin.into().validate()?;
            mover.validate()?;
            let mut ctx = MoverPlaneContext {
                stopped: false,
                world: self,
                visitor,
                state: LocalCallbackState::new(),
            };
            let _call = self.enter_world_call()?;
            unsafe {
                ffi::b3World_CollideMover(
                    self.raw(),
                    origin.into_raw(),
                    mover.raw(),
                    filter.raw(),
                    Some(mover_plane_trampoline::<F>),
                    (&mut ctx as *mut MoverPlaneContext<_>).cast(),
                )
            };
            ctx.state.drain()
        })();
        drop(owner_call_frame);
        result
    }
}

struct OverlapContext<'a, F> {
    stopped: bool,
    world: &'a World,
    visitor: F,
    state: LocalCallbackState,
}

unsafe extern "C" fn overlap_trampoline<F>(
    shape_id: ffi::b3ShapeId,
    context: *mut std::ffi::c_void,
) -> bool
where
    F: FnMut(ShapeId) -> bool,
{
    let ctx = unsafe { &mut *context.cast::<OverlapContext<'_, F>>() };
    if ctx.stopped {
        return false;
    }
    let OverlapContext {
        stopped,
        world,
        visitor,
        state,
    } = ctx;
    let mut pending_error = None;
    let keep_going = state.invoke(false, || {
        let shape_id = match world.state().storage.resolve_shape(shape_id) {
            Ok(shape_id) => shape_id,
            Err(error) => {
                pending_error = Some(error);
                return false;
            }
        };
        visitor(shape_id)
    });
    *stopped = !keep_going;
    match pending_error {
        Some(error) => state.fail(error, false),
        None => keep_going,
    }
}

struct CastContext<'a, F> {
    world: &'a World,
    min_fraction: f32,
    visitor: F,
    state: LocalCallbackState,
}

unsafe extern "C" fn cast_trampoline<F>(
    shape_id: ffi::b3ShapeId,
    point: ffi::b3Pos,
    normal: ffi::b3Vec3,
    fraction: f32,
    user_material_id: u64,
    triangle_index: i32,
    child_index: i32,
    context: *mut std::ffi::c_void,
) -> f32
where
    F: FnMut(RayHit) -> f32,
{
    let ctx = unsafe { &mut *context.cast::<CastContext<'_, F>>() };
    let CastContext {
        world,
        min_fraction,
        visitor,
        state,
    } = ctx;
    let mut pending_error = None;
    let next_fraction = state.invoke(0.0, || {
        let shape_id = match world.state().storage.resolve_shape(shape_id) {
            Ok(shape_id) => shape_id,
            Err(error) => {
                pending_error = Some(error);
                return 0.0;
            }
        };
        let hit = RayHit {
            shape_id,
            point: Pos::from_raw(point),
            normal: Vec3::from_raw(normal),
            fraction,
            user_material_id,
            triangle_index,
            child_index,
        };
        let next_fraction = visitor(hit);
        if !next_fraction.is_finite() || next_fraction == 0.0 {
            *min_fraction = 0.0;
        } else if next_fraction < 0.0 {
            return -1.0;
        } else if next_fraction > 1.0 {
            pending_error = Some(validation::invalid(
                "world.cast.clip_fraction",
                crate::error::InvalidValueReason::OutOfRange,
            ));
            return 0.0;
        } else {
            // Box3D carries the last callback value into the next tree.
            *min_fraction = min_fraction.min(next_fraction);
        }
        *min_fraction
    });
    match pending_error {
        Some(error) => state.fail(error, 0.0),
        None => next_fraction,
    }
}

struct MoverPlaneContext<'a, F> {
    stopped: bool,
    world: &'a World,
    visitor: F,
    state: LocalCallbackState,
}

const MAX_MOVER_PLANE_BATCH_SIZE: i32 = 64;

unsafe extern "C" fn mover_plane_trampoline<F>(
    shape_id: ffi::b3ShapeId,
    plane: *const ffi::b3PlaneResult,
    plane_count: i32,
    context: *mut std::ffi::c_void,
) -> bool
where
    F: FnMut(MoverPlane) -> bool,
{
    let ctx = unsafe { &mut *context.cast::<MoverPlaneContext<'_, F>>() };
    if ctx.stopped {
        return false;
    }
    let MoverPlaneContext {
        stopped,
        world,
        visitor,
        state,
    } = ctx;
    let mut pending_error = None;
    let keep_going = state.invoke(false, || {
        if plane.is_null()
            || !plane.is_aligned()
            || !(1..=MAX_MOVER_PLANE_BATCH_SIZE).contains(&plane_count)
        {
            pending_error = Some(Error::NativeFailure);
            return false;
        }

        let planes = unsafe { std::slice::from_raw_parts(plane, plane_count as usize) };
        let shape_id = match world.state().storage.resolve_shape(shape_id) {
            Ok(shape_id) => shape_id,
            Err(error) => {
                pending_error = Some(error);
                return false;
            }
        };
        for raw_plane in planes {
            let mover_plane = MoverPlane::from_raw(shape_id, *raw_plane);
            if !visitor(mover_plane) {
                return false;
            }
        }

        true
    });
    *stopped = !keep_going;
    match pending_error {
        Some(error) => state.fail(error, false),
        None => keep_going,
    }
}
