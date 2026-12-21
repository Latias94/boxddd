use super::{
    BoxHull, Capsule, Hull, MeshData, ShapeHull, ShapeMesh, ShapeType, Sphere, SurfaceMaterial,
    validate_compound_layout, validate_mesh_scale,
};
#[cfg(test)]
use super::{ShapeDropEvent, record_shape_drop};
use super::{cleanup_local_owner, create_native_owner};
use crate::Foundation;
use crate::core::callback_state::LocalCallbackState;
use crate::core::foundation::OrdinaryLease;
use crate::core::{callback_state, validation};
use crate::error::{Error, InvalidValueReason, Result};
use crate::types::{Aabb, Transform, Vec3};
use boxddd_sys::ffi;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::marker::PhantomData;
use std::ptr::NonNull;
use std::rc::Rc;
use std::slice;

/// Maximum number of material slots a compound mesh child can reference.
pub const MAX_COMPOUND_MESH_MATERIALS: usize = u8::MAX as usize + 1;

fn validate_child_aabb(context: &'static str, bounds: Aabb) -> Result<()> {
    if !bounds.is_valid() {
        return Err(validation::invalid(context, InvalidValueReason::OutOfRange));
    }
    // b3AABB_Center and b3AABB_Extents halve the sum and difference only
    // after computing them in f32.
    validation::vec3(context, bounds.lower_bound.plus(bounds.upper_bound))?;
    validation::vec3(context, bounds.upper_bound.minus(bounds.lower_bound))
}

#[derive(Debug)]
/// Owned compound shape data allocated by Box3D.
///
/// A compound stores multiple primitive children and shared geometry resources
/// in a single native allocation.
pub struct Compound {
    inner: Option<CompoundInner>,
}

#[derive(Debug)]
struct CompoundInner {
    raw: NonNull<ffi::b3CompoundData>,
    _foundation_lease: OrdinaryLease,
    _not_send_sync: PhantomData<Rc<()>>,
}

impl CompoundInner {
    fn destroy(self) {
        let owner = callback_state::RetainOnUnwind::new(self);
        unsafe { ffi::b3DestroyCompound(owner.raw.as_ptr()) };
        #[cfg(test)]
        record_shape_drop(ShapeDropEvent::CompoundBacking);
        owner.finish();
    }
}

impl Compound {
    /// Checks Box3D's compound version, size and tree bounds. This shallow
    /// format check does not authorize dereferencing arbitrary child offsets.
    pub fn validate_bytes(bytes: &[u8]) -> Result<bool> {
        let _call = Foundation::enter_transient_call()?;
        let len = validation::count_i32("compound.bytes", bytes.len())?;
        // The native validator casts its input to a b3CompoundData pointer.
        let mut aligned;
        let ptr = if bytes.as_ptr().cast::<ffi::b3CompoundData>().is_aligned() {
            bytes.as_ptr()
        } else {
            aligned = Vec::<std::mem::MaybeUninit<ffi::b3CompoundData>>::new();
            aligned
                .try_reserve_exact(bytes.len().div_ceil(size_of::<ffi::b3CompoundData>()))
                .map_err(|_| Error::AllocationFailed)?;
            unsafe {
                std::ptr::copy_nonoverlapping(
                    bytes.as_ptr(),
                    aligned.as_mut_ptr().cast(),
                    bytes.len(),
                )
            };
            aligned.as_ptr().cast()
        };
        Ok(!unsafe { ffi::b3ValidateCompound(ptr, len) }.is_null())
    }

    #[inline]
    /// Starts a compound builder.
    pub fn builder<'a>() -> CompoundBuilder<'a> {
        CompoundBuilder::new()
    }

    /// Creates a compound containing exactly one sphere child.
    pub fn single_sphere(sphere: Sphere, material: SurfaceMaterial) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        Self::builder().with_sphere(sphere, material)?.build()
    }

    #[inline]
    /// Returns the native byte count of the compound data.
    pub fn byte_count(&self) -> i32 {
        unsafe { self.inner().raw.as_ref().byteCount }
    }

    #[inline]
    /// Returns the total number of child shapes.
    pub fn child_count(&self) -> i32 {
        unsafe {
            let raw = self.inner().raw.as_ref();
            raw.capsuleCount + raw.hullCount + raw.meshCount + raw.sphereCount
        }
    }

    #[inline]
    /// Returns the number of capsule children.
    pub fn capsule_count(&self) -> i32 {
        unsafe { self.inner().raw.as_ref().capsuleCount }
    }

    #[inline]
    /// Returns the number of hull children.
    pub fn hull_count(&self) -> i32 {
        unsafe { self.inner().raw.as_ref().hullCount }
    }

    #[inline]
    /// Returns the number of mesh children.
    pub fn mesh_count(&self) -> i32 {
        unsafe { self.inner().raw.as_ref().meshCount }
    }

    #[inline]
    /// Returns the number of sphere children.
    pub fn sphere_count(&self) -> i32 {
        unsafe { self.inner().raw.as_ref().sphereCount }
    }

    #[inline]
    /// Returns the number of material records stored by the compound.
    pub fn material_count(&self) -> i32 {
        unsafe { self.inner().raw.as_ref().materialCount }
    }

    #[inline]
    /// Returns the number of shared hull resources stored by the compound.
    pub fn shared_hull_count(&self) -> i32 {
        unsafe { self.inner().raw.as_ref().sharedHullCount }
    }

    #[inline]
    /// Returns the number of shared mesh resources stored by the compound.
    pub fn shared_mesh_count(&self) -> i32 {
        unsafe { self.inner().raw.as_ref().sharedMeshCount }
    }

    /// Returns a material by compound material index.
    pub fn material(&self, index: i32) -> Result<SurfaceMaterial> {
        callback_state::check_not_in_callback()?;
        if index < 0 || index >= self.material_count() {
            return Err(validation::invalid(
                "compound.material_index",
                InvalidValueReason::OutOfRange,
            ));
        }
        let _call = self.inner()._foundation_lease.enter_call()?;
        let materials = unsafe { ffi::b3GetCompoundMaterials(self.as_ptr()) };
        unsafe { materials.add(index as usize).as_ref() }
            .copied()
            .map(SurfaceMaterial::from_raw)
            .ok_or(Error::NativeFailure)
    }

    /// Returns a child by flattened child index.
    pub fn child(&self, index: i32) -> Result<CompoundChild<'_>> {
        callback_state::check_not_in_callback()?;
        if index < 0 || index >= self.child_count() {
            return Err(validation::invalid(
                "compound.child_index",
                InvalidValueReason::OutOfRange,
            ));
        }
        let _call = self.inner()._foundation_lease.enter_call()?;
        CompoundChild::from_raw(unsafe { ffi::b3GetCompoundChild(self.as_ptr(), index) })
    }

    /// Returns a capsule child by capsule-child index.
    pub fn capsule_child(&self, index: i32) -> Result<CompoundCapsule> {
        callback_state::check_not_in_callback()?;
        if index < 0 || index >= self.capsule_count() {
            return Err(validation::invalid(
                "compound.capsule_index",
                InvalidValueReason::OutOfRange,
            ));
        }
        let _call = self.inner()._foundation_lease.enter_call()?;
        let raw = unsafe { ffi::b3GetCompoundCapsule(self.as_ptr(), index) };
        Ok(CompoundCapsule::from_raw(raw))
    }

    /// Returns a hull child by hull-child index.
    pub fn hull_child(&self, index: i32) -> Result<CompoundHull<'_>> {
        callback_state::check_not_in_callback()?;
        if index < 0 || index >= self.hull_count() {
            return Err(validation::invalid(
                "compound.hull_index",
                InvalidValueReason::OutOfRange,
            ));
        }
        let _call = self.inner()._foundation_lease.enter_call()?;
        let raw = unsafe { ffi::b3GetCompoundHull(self.as_ptr(), index) };
        CompoundHull::from_raw(raw)
    }

    /// Returns a mesh child by mesh-child index.
    pub fn mesh_child(&self, index: i32) -> Result<CompoundMesh<'_>> {
        callback_state::check_not_in_callback()?;
        if index < 0 || index >= self.mesh_count() {
            return Err(validation::invalid(
                "compound.mesh_index",
                InvalidValueReason::OutOfRange,
            ));
        }
        let _call = self.inner()._foundation_lease.enter_call()?;
        let raw = unsafe { ffi::b3GetCompoundMesh(self.as_ptr(), index) };
        CompoundMesh::from_raw(raw)
    }

    /// Returns a sphere child by sphere-child index.
    pub fn sphere_child(&self, index: i32) -> Result<CompoundSphere> {
        callback_state::check_not_in_callback()?;
        if index < 0 || index >= self.sphere_count() {
            return Err(validation::invalid(
                "compound.sphere_index",
                InvalidValueReason::OutOfRange,
            ));
        }
        let _call = self.inner()._foundation_lease.enter_call()?;
        let raw = unsafe { ffi::b3GetCompoundSphere(self.as_ptr(), index) };
        Ok(CompoundSphere::from_raw(raw))
    }

    /// Collects compound children whose bounds overlap an AABB.
    pub fn query_aabb(&self, aabb: Aabb) -> Result<Vec<CompoundQueryHit<'_>>> {
        let mut out = Vec::new();
        self.query_aabb_into(aabb, &mut out)?;
        Ok(out)
    }

    /// Writes compound children whose bounds overlap an AABB into `out`.
    pub fn query_aabb_into<'a>(
        &'a self,
        aabb: Aabb,
        out: &mut Vec<CompoundQueryHit<'a>>,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        crate::core::ffi_vec::replace_by_appending(out, |out| {
            self.visit_query_aabb(aabb, |hit| {
                out.push(hit);
                true
            })
        })
    }

    /// Visits compound children whose bounds overlap an AABB.
    ///
    /// Return `false` from the visitor to stop traversal early.
    pub fn visit_query_aabb<'a, F>(&'a self, aabb: Aabb, visitor: F) -> Result<()>
    where
        F: FnMut(CompoundQueryHit<'a>) -> bool,
    {
        callback_state::check_not_in_callback()?;
        {
            let aabb = aabb.validate()?;
            let owner_call_frame = callback_state::OwnerCallFrame::enter();
            let mut ctx = CompoundQueryContext {
                visitor,
                state: LocalCallbackState::new(),
                _lifetime: PhantomData,
            };
            {
                let _call = self.inner()._foundation_lease.enter_call()?;
                unsafe {
                    ffi::b3QueryCompound(
                        self.as_ptr(),
                        aabb.into_raw(),
                        Some(compound_query_trampoline::<F>),
                        (&mut ctx as *mut CompoundQueryContext<'a, F>).cast(),
                    );
                }
            }
            let result = ctx.state.drain();
            drop(ctx);
            drop(owner_call_frame);
            result
        }
    }

    #[inline]
    pub(crate) fn as_ptr(&self) -> *const ffi::b3CompoundData {
        self.inner().raw.as_ptr()
    }

    fn from_native(create: impl FnOnce() -> *mut ffi::b3CompoundData) -> Result<Self> {
        create_native_owner(create)
            .map(|(raw, foundation_lease)| CompoundInner {
                raw,
                _foundation_lease: foundation_lease,
                _not_send_sync: PhantomData,
            })
            .map(|inner| Self { inner: Some(inner) })
    }

    fn inner(&self) -> &CompoundInner {
        self.inner
            .as_ref()
            .expect("live compound always owns its complete inner")
    }
}

impl Drop for Compound {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.take() {
            cleanup_local_owner(inner, CompoundInner::destroy);
        }
    }
}

#[derive(Debug)]
/// Builder for `Compound`.
///
/// Borrowed hull and mesh inputs must outlive the builder until `build` is
/// called because Box3D reads them during compound creation.
pub struct CompoundBuilder<'a> {
    capsules: Vec<ffi::b3CompoundCapsuleDef>,
    hulls: Vec<ffi::b3CompoundHullDef>,
    meshes: Vec<ffi::b3CompoundMeshDef>,
    mesh_materials: Vec<Box<[ffi::b3SurfaceMaterial]>>,
    spheres: Vec<ffi::b3CompoundSphereDef>,
    bounds: Option<Aabb>,
    error: Option<Error>,
    _lifetime: PhantomData<&'a ()>,
}

impl<'a> CompoundBuilder<'a> {
    #[inline]
    /// Creates an empty compound builder.
    pub fn new() -> Self {
        Self {
            capsules: Vec::new(),
            hulls: Vec::new(),
            meshes: Vec::new(),
            mesh_materials: Vec::new(),
            spheres: Vec::new(),
            bounds: None,
            error: None,
            _lifetime: PhantomData,
        }
    }

    /// Adds a sphere child, storing any validation error until `build`.
    pub fn sphere(mut self, sphere: Sphere, material: SurfaceMaterial) -> Self {
        if let Err(error) = self.add_sphere(sphere, material) {
            self.error = Some(error);
        }
        self
    }

    /// Adds a sphere child and returns validation errors immediately.
    pub fn with_sphere(mut self, sphere: Sphere, material: SurfaceMaterial) -> Result<Self> {
        self.add_sphere(sphere, material)?;
        Ok(self)
    }

    /// Adds a sphere child to the builder in place.
    pub fn add_sphere(&mut self, sphere: Sphere, material: SurfaceMaterial) -> Result<&mut Self> {
        sphere.validate()?;
        material.validate()?;
        self.validate_additional_child()?;
        let _call = Foundation::enter_transient_call()?;
        self.include_child_aabb("compound.sphere.aabb", unsafe {
            ffi::b3ComputeSphereAABB(sphere.raw(), Transform::IDENTITY.into_raw())
        })?;
        self.spheres.push(ffi::b3CompoundSphereDef {
            sphere: *sphere.raw(),
            material: material.into_raw(),
        });
        Ok(self)
    }

    /// Adds a capsule child, storing any validation error until `build`.
    pub fn capsule(mut self, capsule: Capsule, material: SurfaceMaterial) -> Self {
        if let Err(error) = self.add_capsule(capsule, material) {
            self.error = Some(error);
        }
        self
    }

    /// Adds a capsule child and returns validation errors immediately.
    pub fn with_capsule(mut self, capsule: Capsule, material: SurfaceMaterial) -> Result<Self> {
        self.add_capsule(capsule, material)?;
        Ok(self)
    }

    /// Adds a capsule child to the builder in place.
    pub fn add_capsule(
        &mut self,
        capsule: Capsule,
        material: SurfaceMaterial,
    ) -> Result<&mut Self> {
        capsule.validate()?;
        material.validate()?;
        self.validate_additional_child()?;
        let _call = Foundation::enter_transient_call()?;
        self.include_child_aabb("compound.capsule.aabb", unsafe {
            ffi::b3ComputeCapsuleAABB(capsule.raw(), Transform::IDENTITY.into_raw())
        })?;
        self.capsules.push(ffi::b3CompoundCapsuleDef {
            capsule: *capsule.raw(),
            material: material.into_raw(),
        });
        Ok(self)
    }

    /// Adds a hull child, storing any validation error until `build`.
    pub fn hull(
        mut self,
        hull: &'a Hull,
        transform: impl Into<Transform>,
        material: SurfaceMaterial,
    ) -> Self {
        if let Err(error) = self.add_hull(hull, transform, material) {
            self.error = Some(error);
        }
        self
    }

    /// Adds a hull child and returns validation errors immediately.
    pub fn with_hull(
        mut self,
        hull: &'a Hull,
        transform: impl Into<Transform>,
        material: SurfaceMaterial,
    ) -> Result<Self> {
        self.add_hull(hull, transform, material)?;
        Ok(self)
    }

    /// Adds a hull child to the builder in place.
    pub fn add_hull(
        &mut self,
        hull: &'a Hull,
        transform: impl Into<Transform>,
        material: SurfaceMaterial,
    ) -> Result<&mut Self> {
        self.add_hull_ptr(hull.as_ptr(), transform.into(), material)
    }

    /// Adds a generated box hull child, storing any validation error until `build`.
    pub fn box_hull(
        mut self,
        hull: &'a BoxHull,
        transform: impl Into<Transform>,
        material: SurfaceMaterial,
    ) -> Self {
        if let Err(error) = self.add_box_hull(hull, transform, material) {
            self.error = Some(error);
        }
        self
    }

    /// Adds a generated box hull child and returns validation errors immediately.
    pub fn with_box_hull(
        mut self,
        hull: &'a BoxHull,
        transform: impl Into<Transform>,
        material: SurfaceMaterial,
    ) -> Result<Self> {
        self.add_box_hull(hull, transform, material)?;
        Ok(self)
    }

    /// Adds a generated box hull child to the builder in place.
    pub fn add_box_hull(
        &mut self,
        hull: &'a BoxHull,
        transform: impl Into<Transform>,
        material: SurfaceMaterial,
    ) -> Result<&mut Self> {
        self.add_hull_ptr(hull.hull_data(), transform.into(), material)
    }

    fn add_hull_ptr(
        &mut self,
        hull: *const ffi::b3HullData,
        transform: Transform,
        material: SurfaceMaterial,
    ) -> Result<&mut Self> {
        transform.validate()?;
        material.validate()?;
        if hull.is_null() {
            return Err(Error::NativeFailure);
        }
        self.validate_additional_child()?;
        let _call = Foundation::enter_transient_call()?;
        self.include_child_aabb("compound.hull.aabb", unsafe {
            ffi::b3ComputeHullAABB(hull, transform.into_raw())
        })?;
        self.hulls.push(ffi::b3CompoundHullDef {
            hull,
            transform: transform.into_raw(),
            material: material.into_raw(),
        });
        Ok(self)
    }

    /// Adds a mesh child, storing any validation error until `build`.
    pub fn mesh(
        mut self,
        mesh: &'a MeshData,
        transform: impl Into<Transform>,
        scale: impl Into<Vec3>,
        materials: impl AsRef<[SurfaceMaterial]>,
    ) -> Self {
        if let Err(error) = self.add_mesh(mesh, transform, scale, materials) {
            self.error = Some(error);
        }
        self
    }

    /// Adds a mesh child and returns validation errors immediately.
    pub fn with_mesh(
        mut self,
        mesh: &'a MeshData,
        transform: impl Into<Transform>,
        scale: impl Into<Vec3>,
        materials: impl AsRef<[SurfaceMaterial]>,
    ) -> Result<Self> {
        self.add_mesh(mesh, transform, scale, materials)?;
        Ok(self)
    }

    /// Adds a mesh child to the builder in place.
    ///
    /// `materials` must contain exactly `mesh.material_count()` entries and no
    /// more than `MAX_COMPOUND_MESH_MATERIALS` entries.
    pub fn add_mesh(
        &mut self,
        mesh: &'a MeshData,
        transform: impl Into<Transform>,
        scale: impl Into<Vec3>,
        materials: impl AsRef<[SurfaceMaterial]>,
    ) -> Result<&mut Self> {
        let transform = transform.into();
        let scale = validate_mesh_scale(scale.into())?;
        transform.validate()?;
        let materials = materials.as_ref();
        if materials.is_empty() || materials.len() > MAX_COMPOUND_MESH_MATERIALS {
            return Err(validation::invalid(
                "compound.mesh.materials",
                InvalidValueReason::OutOfRange,
            ));
        }
        if materials.len() != mesh.material_count() as usize {
            return Err(validation::invalid(
                "compound.mesh.materials",
                InvalidValueReason::InvalidCombination,
            ));
        }
        let raw_materials: Vec<_> = materials
            .iter()
            .copied()
            .map(|material| {
                material.validate()?;
                Ok(material.into_raw())
            })
            .collect::<Result<_>>()?;
        self.validate_additional_child()?;
        let _call = Foundation::enter_transient_call()?;
        self.include_child_aabb("compound.mesh.aabb", unsafe {
            ffi::b3ComputeMeshAABB(mesh.as_ptr(), transform.into_raw(), scale.into_raw())
        })?;
        self.mesh_materials.push(raw_materials.into_boxed_slice());
        let material_ptr = self
            .mesh_materials
            .last()
            .expect("just pushed mesh materials")
            .as_ptr();
        self.meshes.push(ffi::b3CompoundMeshDef {
            meshData: mesh.as_ptr(),
            transform: transform.into_raw(),
            scale: scale.into_raw(),
            materials: material_ptr,
            materialCount: materials.len() as i32,
        });
        Ok(self)
    }

    /// Builds the compound data.
    pub fn build(mut self) -> Result<Compound> {
        callback_state::check_not_in_callback()?;
        if let Some(error) = self.error {
            return Err(error);
        }
        self.validate_layout()?;
        if let Some(bounds) = self.bounds {
            validate_child_aabb("compound.aabb", bounds)?;
        }
        let def = ffi::b3CompoundDef {
            capsules: self.capsules.as_mut_ptr(),
            capsuleCount: self.capsules.len() as i32,
            hulls: self.hulls.as_mut_ptr(),
            hullCount: self.hulls.len() as i32,
            meshes: self.meshes.as_mut_ptr(),
            meshCount: self.meshes.len() as i32,
            spheres: self.spheres.as_mut_ptr(),
            sphereCount: self.spheres.len() as i32,
        };
        Compound::from_native(|| unsafe { ffi::b3CreateCompound(&def) })
    }

    fn include_child_aabb(&mut self, context: &'static str, raw: ffi::b3AABB) -> Result<()> {
        let child = Aabb::from_raw(raw);
        validate_child_aabb(context, child)?;
        let bounds = self.bounds.get_or_insert(child);
        let lo = &mut bounds.lower_bound;
        let hi = &mut bounds.upper_bound;
        lo.x = lo.x.min(child.lower_bound.x);
        lo.y = lo.y.min(child.lower_bound.y);
        lo.z = lo.z.min(child.lower_bound.z);
        hi.x = hi.x.max(child.upper_bound.x);
        hi.y = hi.y.max(child.upper_bound.y);
        hi.z = hi.z.max(child.upper_bound.z);
        Ok(())
    }

    fn child_count(&self) -> usize {
        self.capsules.len() + self.hulls.len() + self.meshes.len() + self.spheres.len()
    }

    fn validate_layout(&self) -> Result<()> {
        let materials = self
            .capsules
            .iter()
            .map(|c| &c.material)
            .chain(self.hulls.iter().map(|h| &h.material))
            .chain(self.mesh_materials.iter().flatten())
            .chain(self.spheres.iter().map(|s| &s.material));
        let mut unique = HashSet::new();
        let mut slots = 0;
        for m in materials {
            // b3CompareMaterials uses memcmp, including the sign of zero.
            // SurfaceMaterial::into_raw always zeroes the explicit padding.
            unique.insert((
                m.friction.to_bits(),
                m.restitution.to_bits(),
                m.rollingResistance.to_bits(),
                m.tangentVelocity.x.to_bits(),
                m.tangentVelocity.y.to_bits(),
                m.tangentVelocity.z.to_bits(),
                m.userMaterialId,
                m.customColor,
            ));
            if unique.len() > u16::MAX as usize {
                return Err(validation::invalid(
                    "compound.materials",
                    InvalidValueReason::OutOfRange,
                ));
            }
            slots += 1;
        }

        // The builder borrows each owner until build completes. Equal pointers
        // always share storage, even across different transforms or materials.
        let mut geometry = HashMap::<*const c_void, usize>::new();
        for child in &self.hulls {
            geometry
                .entry(child.hull.cast())
                .or_insert_with(|| unsafe { (*child.hull).byteCount as usize });
        }
        for child in &self.meshes {
            geometry
                .entry(child.meshData.cast())
                .or_insert_with(|| unsafe { (*child.meshData).byteCount as usize });
        }
        validate_compound_layout(
            self.child_count(),
            slots,
            unique.len(),
            geometry.into_values(),
        )
    }

    fn validate_additional_child(&self) -> Result<()> {
        if self.child_count() + 1 < ffi::B3_MAX_CHILD_SHAPES as usize {
            Ok(())
        } else {
            Err(validation::invalid(
                "compound.children",
                InvalidValueReason::OutOfRange,
            ))
        }
    }
}

impl<'a> Default for CompoundBuilder<'a> {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
/// Capsule child returned from a compound.
pub struct CompoundCapsule {
    /// Capsule geometry.
    pub capsule: Capsule,
    /// Index into the compound material table.
    pub material_index: i32,
}

impl CompoundCapsule {
    #[inline]
    const fn from_raw(raw: ffi::b3CompoundCapsule) -> Self {
        Self {
            capsule: Capsule::from_raw(raw.capsule),
            material_index: raw.materialIndex as i32,
        }
    }
}

#[derive(Copy, Clone, Debug)]
/// Hull child returned from a compound.
pub struct CompoundHull<'a> {
    /// Borrowed hull geometry.
    pub hull: ShapeHull<'a>,
    /// Child transform in compound-local space.
    pub transform: Transform,
    /// Index into the compound material table.
    pub material_index: i32,
}

impl<'a> CompoundHull<'a> {
    fn from_raw(raw: ffi::b3CompoundHull) -> Result<Self> {
        unsafe { raw.hull.as_ref() }
            .map(|hull| Self {
                hull: ShapeHull::from_raw(hull),
                transform: Transform::from_raw(raw.transform),
                material_index: raw.materialIndex as i32,
            })
            .ok_or(Error::NativeFailure)
    }
}

#[derive(Copy, Clone, Debug)]
/// Mesh child returned from a compound.
pub struct CompoundMesh<'a> {
    /// Borrowed mesh geometry and per-child scale.
    pub mesh: ShapeMesh<'a>,
    /// Child transform in compound-local space.
    pub transform: Transform,
    /// Material indices used by the mesh child's material slots.
    pub material_indices: &'a [u16],
}

impl<'a> CompoundMesh<'a> {
    fn from_raw(raw: ffi::b3CompoundMesh) -> Result<Self> {
        if raw.materialIndices.is_null()
            || !(1..=MAX_COMPOUND_MESH_MATERIALS as i32).contains(&raw.materialCount)
        {
            return Err(Error::NativeFailure);
        }
        ShapeMesh::from_raw(ffi::b3Mesh {
            data: raw.meshData,
            scale: raw.scale,
        })
        .map(|mesh| Self {
            mesh,
            transform: Transform::from_raw(raw.transform),
            material_indices: unsafe {
                slice::from_raw_parts(raw.materialIndices, raw.materialCount as usize)
            },
        })
        .ok_or(Error::NativeFailure)
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
/// Sphere child returned from a compound.
pub struct CompoundSphere {
    /// Sphere geometry.
    pub sphere: Sphere,
    /// Index into the compound material table.
    pub material_index: i32,
}

impl CompoundSphere {
    #[inline]
    const fn from_raw(raw: ffi::b3CompoundSphere) -> Self {
        Self {
            sphere: Sphere::from_raw(raw.sphere),
            material_index: raw.materialIndex as i32,
        }
    }
}

#[derive(Copy, Clone, Debug)]
/// Flattened child returned from generic compound indexing and queries.
///
/// Hull and mesh children borrow native storage owned by the parent
/// [`Compound`]. Keep this value scoped to the compound borrow that produced it.
pub struct CompoundChild<'a> {
    /// Child geometry stored by a compound shape.
    pub shape: CompoundChildShape<'a>,
    /// Child transform in compound-local space.
    pub transform: Transform,
    /// Material indices used by the child.
    pub material_indices: &'a [u16],
}

impl<'a> CompoundChild<'a> {
    fn from_raw(raw: ffi::b3ChildShape) -> Result<Self> {
        if raw.materialIndices.is_null()
            || !(1..=MAX_COMPOUND_MESH_MATERIALS as i32).contains(&raw.materialCount)
        {
            return Err(Error::NativeFailure);
        }
        let shape = match ShapeType::from_raw(raw.type_) {
            Some(ShapeType::Capsule) => CompoundChildShape::Capsule(Capsule::from_raw(unsafe {
                raw.__bindgen_anon_1.capsule
            })),
            Some(ShapeType::Hull) => {
                let hull = unsafe { raw.__bindgen_anon_1.hull.as_ref() }
                    .map(ShapeHull::from_raw)
                    .ok_or(Error::NativeFailure)?;
                CompoundChildShape::Hull(hull)
            }
            Some(ShapeType::Mesh) => {
                let mesh = ShapeMesh::from_raw(unsafe { raw.__bindgen_anon_1.mesh })
                    .ok_or(Error::NativeFailure)?;
                CompoundChildShape::Mesh(mesh)
            }
            Some(ShapeType::Sphere) => {
                CompoundChildShape::Sphere(Sphere::from_raw(unsafe { raw.__bindgen_anon_1.sphere }))
            }
            _ => return Err(Error::NativeFailure),
        };
        Ok(Self {
            shape,
            transform: Transform::from_raw(raw.transform),
            material_indices: unsafe {
                slice::from_raw_parts(raw.materialIndices, raw.materialCount as usize)
            },
        })
    }

    #[inline]
    /// Returns the child shape type.
    pub const fn shape_type(&self) -> ShapeType {
        self.shape.shape_type()
    }

    #[inline]
    /// Returns the first material index for the child.
    pub const fn primary_material_index(&self) -> i32 {
        self.material_indices[0] as i32
    }
}

#[derive(Copy, Clone, Debug)]
/// Hit returned by a compound AABB query.
///
/// The contained child borrows native storage owned by the queried
/// [`Compound`]. Do not retain it beyond the compound borrow.
pub struct CompoundQueryHit<'a> {
    /// Flattened child index hit by the query.
    pub child_index: i32,
    /// Borrowed child data for the hit.
    pub child: CompoundChild<'a>,
}

struct CompoundQueryContext<'a, F> {
    visitor: F,
    state: LocalCallbackState,
    _lifetime: PhantomData<&'a Compound>,
}

unsafe extern "C" fn compound_query_trampoline<'a, F>(
    compound: *const ffi::b3CompoundData,
    child_index: i32,
    context: *mut c_void,
) -> bool
where
    F: FnMut(CompoundQueryHit<'a>) -> bool,
{
    struct PanicFailureGuard<'a> {
        state: &'a mut LocalCallbackState,
        armed: bool,
    }

    impl PanicFailureGuard<'_> {
        fn fail<R>(&mut self, error: Error, fallback: R) -> R {
            let result = self.state.fail(error, fallback);
            self.armed = false;
            result
        }

        fn disarm(&mut self) {
            self.armed = false;
        }
    }

    impl Drop for PanicFailureGuard<'_> {
        fn drop(&mut self) {
            if self.armed {
                self.state.fail(Error::CallbackPanicked, ());
            }
        }
    }

    let ctx = unsafe { &mut *context.cast::<CompoundQueryContext<'a, F>>() };
    let mut boundary = LocalCallbackState::new();
    boundary.invoke(false, || {
        let CompoundQueryContext { visitor, state, .. } = ctx;
        let mut panic_failure = PanicFailureGuard { state, armed: true };
        if panic_failure.state.has_failed() {
            panic_failure.disarm();
            return false;
        }

        if compound.is_null() || child_index < 0 {
            return panic_failure.fail(Error::NativeFailure, false);
        }

        let raw_child = unsafe { ffi::b3GetCompoundChild(compound, child_index) };
        let child = match CompoundChild::from_raw(raw_child) {
            Ok(child) => child,
            Err(error) => return panic_failure.fail(error, false),
        };
        let hit = CompoundQueryHit { child_index, child };
        let result = visitor(hit);
        panic_failure.disarm();
        result
    })
}

#[derive(Copy, Clone, Debug)]
/// Shape variants that can appear inside a compound child.
pub enum CompoundChildShape<'a> {
    /// Capsule child geometry.
    Capsule(Capsule),
    /// Hull child geometry.
    Hull(ShapeHull<'a>),
    /// Mesh child geometry.
    Mesh(ShapeMesh<'a>),
    /// Sphere child geometry.
    Sphere(Sphere),
}

impl<'a> CompoundChildShape<'a> {
    #[inline]
    /// Returns the shape type represented by this variant.
    pub const fn shape_type(&self) -> ShapeType {
        match self {
            Self::Capsule(_) => ShapeType::Capsule,
            Self::Hull(_) => ShapeType::Hull,
            Self::Mesh(_) => ShapeType::Mesh,
            Self::Sphere(_) => ShapeType::Sphere,
        }
    }
}
