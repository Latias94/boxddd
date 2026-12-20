#[cfg(test)]
use super::{ShapeDropEvent, record_shape_drop};
use super::{cleanup_local_owner, create_native_owner};
use super::{layout, validate_mesh_scale, validate_positive_vec3};
use crate::core::callback_state::LocalCallbackState;
use crate::core::foundation::OrdinaryLease;
use crate::core::{callback_state, validation};
use crate::error::{InvalidValueReason, Result};
use crate::types::{Aabb, Vec3};
use boxddd_sys::ffi;
use std::ffi::c_void;
use std::marker::PhantomData;
use std::ptr::NonNull;
use std::rc::Rc;

fn triangle_area_squared(a: Vec3, b: Vec3, c: Vec3) -> f32 {
    let ab = Vec3::new(b.x - a.x, b.y - a.y, b.z - a.z);
    let ac = Vec3::new(c.x - a.x, c.y - a.y, c.z - a.z);
    let cross = Vec3::new(
        ab.y * ac.z - ab.z * ac.y,
        ab.z * ac.x - ab.x * ac.z,
        ab.x * ac.y - ab.y * ac.x,
    );
    cross.x * cross.x + cross.y * cross.y + cross.z * cross.z
}

#[derive(Copy, Clone, Debug, PartialEq)]
/// Options controlling mesh cooking.
pub struct MeshDataOptions {
    /// Vertex welding tolerance used when `weld_vertices` is enabled.
    pub weld_tolerance: f32,
    /// Whether mesh cooking should merge nearby vertices.
    pub weld_vertices: bool,
    /// Whether input triangles use clockwise winding.
    pub clockwise_winding: bool,
    /// Whether the cooked mesh BVH should use median splitting.
    pub use_median_split: bool,
    /// Whether Box3D should identify internal and boundary edges.
    pub identify_edges: bool,
}

impl MeshDataOptions {
    #[inline]
    /// Creates default mesh cooking options.
    pub const fn new() -> Self {
        Self {
            weld_tolerance: 0.0,
            weld_vertices: false,
            clockwise_winding: false,
            use_median_split: false,
            identify_edges: true,
        }
    }

    #[inline]
    /// Sets the vertex welding tolerance.
    pub const fn weld_tolerance(mut self, weld_tolerance: f32) -> Self {
        self.weld_tolerance = weld_tolerance;
        self
    }

    /// Selects clockwise winding for input triangles.
    pub const fn clockwise_winding(mut self, enabled: bool) -> Self {
        self.clockwise_winding = enabled;
        self
    }

    #[inline]
    /// Enables or disables vertex welding.
    pub const fn weld_vertices(mut self, weld_vertices: bool) -> Self {
        self.weld_vertices = weld_vertices;
        self
    }

    #[inline]
    /// Enables or disables median splitting for the mesh tree.
    pub const fn use_median_split(mut self, use_median_split: bool) -> Self {
        self.use_median_split = use_median_split;
        self
    }

    #[inline]
    /// Enables or disables edge identification during mesh cooking.
    pub const fn identify_edges(mut self, identify_edges: bool) -> Self {
        self.identify_edges = identify_edges;
        self
    }

    fn validate(self) -> Result<()> {
        validation::nonnegative("mesh.weld_tolerance", self.weld_tolerance)
    }
}

impl Default for MeshDataOptions {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug)]
/// Builder for `MeshData` triangle meshes.
pub struct MeshDataBuilder {
    vertices: Vec<Vec3>,
    indices: Vec<i32>,
    material_indices: Option<Vec<u8>>,
    options: MeshDataOptions,
}

impl MeshDataBuilder {
    #[inline]
    /// Starts a mesh builder from vertices and triangle indices.
    pub fn new(vertices: impl Into<Vec<Vec3>>, indices: impl Into<Vec<i32>>) -> Self {
        Self {
            vertices: vertices.into(),
            indices: indices.into(),
            material_indices: None,
            options: MeshDataOptions::default(),
        }
    }

    #[inline]
    /// Sets one material index per triangle.
    pub fn material_indices(mut self, material_indices: impl Into<Vec<u8>>) -> Self {
        self.material_indices = Some(material_indices.into());
        self
    }

    #[inline]
    /// Sets the vertex welding tolerance.
    pub fn weld_tolerance(mut self, weld_tolerance: f32) -> Self {
        self.options.weld_tolerance = weld_tolerance;
        self
    }

    /// Selects clockwise winding for input triangles.
    pub fn clockwise_winding(mut self, enabled: bool) -> Self {
        self.options.clockwise_winding = enabled;
        self
    }

    #[inline]
    /// Enables or disables vertex welding.
    pub fn weld_vertices(mut self, weld_vertices: bool) -> Self {
        self.options.weld_vertices = weld_vertices;
        self
    }

    #[inline]
    /// Enables or disables median splitting for the mesh tree.
    pub fn use_median_split(mut self, use_median_split: bool) -> Self {
        self.options.use_median_split = use_median_split;
        self
    }

    #[inline]
    /// Enables or disables edge identification.
    pub fn identify_edges(mut self, identify_edges: bool) -> Self {
        self.options.identify_edges = identify_edges;
        self
    }

    #[inline]
    /// Cooks the configured mesh into owned Box3D mesh data.
    pub fn build(self) -> Result<MeshData> {
        MeshData::from_triangles(
            &self.vertices,
            &self.indices,
            self.material_indices.as_deref(),
            self.options,
        )
    }
}

#[derive(Debug)]
/// Owned cooked triangle mesh data allocated by Box3D.
///
/// Mesh values own native memory and are intentionally not `Send` or `Sync`.
pub struct MeshData {
    inner: Option<MeshDataInner>,
}

#[derive(Debug)]
struct MeshDataInner {
    raw: NonNull<ffi::b3MeshData>,
    _foundation_lease: OrdinaryLease,
    _not_send_sync: PhantomData<Rc<()>>,
}

impl MeshDataInner {
    fn destroy(self) {
        let owner = callback_state::RetainOnUnwind::new(self);
        unsafe { ffi::b3DestroyMesh(owner.raw.as_ptr()) };
        #[cfg(test)]
        record_shape_drop(ShapeDropEvent::MeshBacking);
        owner.finish();
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
/// Triangle returned by a mesh or height-field overlap query.
pub struct MeshTriangleHit {
    /// First triangle vertex in local shape space.
    pub a: Vec3,
    /// Second triangle vertex in local shape space.
    pub b: Vec3,
    /// Third triangle vertex in local shape space.
    pub c: Vec3,
    /// Index of the triangle in the source mesh or height field.
    pub triangle_index: i32,
}

impl MeshData {
    #[inline]
    /// Starts a mesh builder from vertices and triangle indices.
    pub fn builder(
        vertices: impl Into<Vec<Vec3>>,
        indices: impl Into<Vec<i32>>,
    ) -> MeshDataBuilder {
        MeshDataBuilder::new(vertices, indices)
    }

    /// Cooks triangle vertices and indices into owned mesh data.
    pub fn from_triangles(
        vertices: impl AsRef<[Vec3]>,
        indices: impl AsRef<[i32]>,
        material_indices: Option<&[u8]>,
        options: MeshDataOptions,
    ) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        options.validate()?;
        let vertices = vertices.as_ref();
        let indices = indices.as_ref();
        if vertices.len() < 3 {
            return Err(validation::invalid(
                "mesh.vertices",
                InvalidValueReason::OutOfRange,
            ));
        }
        let vertex_count = validation::count_i32("mesh.vertices", vertices.len())?;
        if indices.is_empty() {
            return Err(validation::invalid(
                "mesh.indices",
                InvalidValueReason::OutOfRange,
            ));
        }
        if indices.len() % 3 != 0 {
            return Err(validation::invalid(
                "mesh.indices",
                InvalidValueReason::Malformed,
            ));
        }
        let triangle_count = indices.len() / 3;
        let triangle_count_i32 = validation::count_i32("mesh.triangles", triangle_count)?;
        if let Some(material_indices) = material_indices
            && material_indices.len() != triangle_count
        {
            return Err(validation::invalid(
                "mesh.material_indices",
                InvalidValueReason::InvalidCombination,
            ));
        }

        let weld = options.weld_vertices && options.weld_tolerance > 0.0;
        layout::mesh(vertices.len(), triangle_count, options.identify_edges, weld)?;
        let cell_size = 2.0 * options.weld_tolerance;
        if weld && (!cell_size.is_finite() || cell_size <= 0.0) {
            return Err(validation::invalid(
                "mesh.weld_tolerance",
                InvalidValueReason::OutOfRange,
            ));
        }
        // Match floorf before widening. The hash also visits adjacent cells.
        let cells = (i32::MIN as f64 + 2.0)..=(i32::MAX as f64 - 2.0);
        for vertex in vertices {
            validation::vec3("mesh.vertices", *vertex)?;
            if weld
                && [vertex.x, vertex.y, vertex.z]
                    .into_iter()
                    .any(|c| !cells.contains(&f64::from((c / cell_size).floor())))
            {
                return Err(validation::invalid(
                    "mesh.vertices",
                    InvalidValueReason::OutOfRange,
                ));
            }
        }

        for &[a, b, c] in indices.as_chunks::<3>().0 {
            if a < 0
                || b < 0
                || c < 0
                || a as usize >= vertices.len()
                || b as usize >= vertices.len()
                || c as usize >= vertices.len()
            {
                return Err(validation::invalid(
                    "mesh.indices",
                    InvalidValueReason::OutOfRange,
                ));
            }
            if triangle_area_squared(
                vertices[a as usize],
                vertices[b as usize],
                vertices[c as usize],
            ) <= f32::MIN_POSITIVE
            {
                return Err(validation::invalid(
                    "mesh.triangles",
                    InvalidValueReason::Malformed,
                ));
            }
        }

        let mut vertices: Vec<ffi::b3Vec3> =
            vertices.iter().map(|vertex| vertex.into_raw()).collect();
        let mut indices = indices.to_vec();
        let mut materials = material_indices.map(<[u8]>::to_vec);
        let def = ffi::b3MeshDef {
            stride: 0,
            clockWiseWinding: options.clockwise_winding,
            vertices: vertices.as_mut_ptr(),
            indices: indices.as_mut_ptr(),
            materialIndices: materials
                .as_mut()
                .map_or(std::ptr::null_mut(), |materials| materials.as_mut_ptr()),
            weldTolerance: options.weld_tolerance,
            vertexCount: vertex_count,
            triangleCount: triangle_count_i32,
            weldVertices: options.weld_vertices,
            useMedianSplit: options.use_median_split,
            identifyEdges: options.identify_edges,
        };

        Self::from_native(|| unsafe { ffi::b3CreateMesh(&def, std::ptr::null_mut(), 0) })
    }

    /// Creates a generated box mesh.
    pub fn box_mesh(
        center: impl Into<Vec3>,
        extent: impl Into<Vec3>,
        identify_edges: bool,
    ) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        let center = center.into();
        let extent = extent.into();
        validation::vec3("mesh.box.center", center)?;
        let extent = validate_positive_vec3("mesh.box.extent", extent)?;
        layout::mesh(8, 12, identify_edges, false)?;
        Self::from_native(|| unsafe {
            ffi::b3CreateBoxMesh(center.into_raw(), extent.into_raw(), identify_edges)
        })
    }

    /// Creates a generated grid mesh.
    pub fn grid_mesh(
        x_count: i32,
        z_count: i32,
        cell_width: f32,
        material_count: i32,
        identify_edges: bool,
    ) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        layout::grid(x_count, z_count, material_count, identify_edges)?;
        validation::positive("mesh.grid.cell_width", cell_width)?;
        Self::from_native(|| unsafe {
            ffi::b3CreateGridMesh(x_count, z_count, cell_width, material_count, identify_edges)
        })
    }

    /// Creates a generated wave mesh.
    pub fn wave_mesh(
        x_count: i32,
        z_count: i32,
        cell_width: f32,
        amplitude: f32,
        row_frequency: f32,
        column_frequency: f32,
    ) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        if x_count < 2 {
            return Err(validation::invalid(
                "mesh.wave.x_count",
                InvalidValueReason::OutOfRange,
            ));
        }
        if z_count < 2 {
            return Err(validation::invalid(
                "mesh.wave.z_count",
                InvalidValueReason::OutOfRange,
            ));
        }
        layout::grid(x_count, z_count, 1, true)?;
        validation::positive("mesh.wave.cell_width", cell_width)?;
        validation::finite("mesh.wave.amplitude", amplitude)?;
        validation::finite("mesh.wave.row_frequency", row_frequency)?;
        validation::finite("mesh.wave.column_frequency", column_frequency)?;
        Self::from_native(|| unsafe {
            ffi::b3CreateWaveMesh(
                x_count,
                z_count,
                cell_width,
                amplitude,
                row_frequency,
                column_frequency,
            )
        })
    }

    /// Creates a generated torus mesh.
    pub fn torus_mesh(
        radial_resolution: i32,
        tubular_resolution: i32,
        radius: f32,
        thickness: f32,
    ) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        if radial_resolution < 3 {
            return Err(validation::invalid(
                "mesh.torus.radial_resolution",
                InvalidValueReason::OutOfRange,
            ));
        }
        if tubular_resolution < 3 {
            return Err(validation::invalid(
                "mesh.torus.tubular_resolution",
                InvalidValueReason::OutOfRange,
            ));
        }
        layout::torus(radial_resolution, tubular_resolution)?;
        validation::positive("mesh.torus.radius", radius)?;
        validation::positive("mesh.torus.thickness", thickness)?;
        Self::from_native(|| unsafe {
            ffi::b3CreateTorusMesh(radial_resolution, tubular_resolution, radius, thickness)
        })
    }

    /// Creates a generated hollow box mesh.
    pub fn hollow_box_mesh(center: impl Into<Vec3>, extent: impl Into<Vec3>) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        let center = center.into();
        let extent = extent.into();
        validation::vec3("mesh.hollow_box.center", center)?;
        let extent = validate_positive_vec3("mesh.hollow_box.extent", extent)?;
        layout::mesh(8, 12, true, false)?;
        Self::from_native(|| unsafe {
            ffi::b3CreateHollowBoxMesh(center.into_raw(), extent.into_raw())
        })
    }

    /// Creates a generated platform mesh.
    pub fn platform_mesh(
        center: impl Into<Vec3>,
        height: f32,
        top_width: f32,
        bottom_width: f32,
    ) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        let center = center.into();
        validation::vec3("mesh.platform.center", center)?;
        validation::positive("mesh.platform.height", height)?;
        validation::positive("mesh.platform.top_width", top_width)?;
        validation::positive("mesh.platform.bottom_width", bottom_width)?;
        layout::mesh(8, 12, true, false)?;
        Self::from_native(|| unsafe {
            ffi::b3CreatePlatformMesh(center.into_raw(), height, top_width, bottom_width)
        })
    }

    #[inline]
    /// Returns the native byte count of the cooked mesh.
    pub fn byte_count(&self) -> i32 {
        unsafe { self.inner().raw.as_ref().byteCount }
    }

    #[inline]
    /// Returns the height of the cooked mesh acceleration tree.
    pub fn tree_height(&self) -> i32 {
        unsafe { self.inner().raw.as_ref().treeHeight }
    }

    #[inline]
    /// Returns the number of cooked mesh vertices.
    pub fn vertex_count(&self) -> i32 {
        unsafe { self.inner().raw.as_ref().vertexCount }
    }

    #[inline]
    /// Returns the number of cooked mesh triangles.
    pub fn triangle_count(&self) -> i32 {
        unsafe { self.inner().raw.as_ref().triangleCount }
    }

    #[inline]
    /// Returns the number of material slots referenced by the cooked mesh.
    pub fn material_count(&self) -> i32 {
        unsafe { self.inner().raw.as_ref().materialCount }
    }

    /// Collects scaled triangles that intersect the AABB using Box3D’s exact
    /// separating axis test (SAT).
    pub fn query_triangles(
        &self,
        bounds: Aabb,
        scale: impl Into<Vec3>,
    ) -> Result<Vec<MeshTriangleHit>> {
        let mut out = Vec::new();
        self.query_triangles_into(bounds, scale, &mut out)?;
        Ok(out)
    }

    /// Writes scaled triangles that pass the exact triangle–AABB intersection
    /// test (SAT) into `out`.
    pub fn query_triangles_into(
        &self,
        bounds: Aabb,
        scale: impl Into<Vec3>,
        out: &mut Vec<MeshTriangleHit>,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        crate::core::ffi_vec::replace_by_appending(out, |out| {
            self.visit_triangles(bounds, scale, |hit| {
                out.push(hit);
                true
            })
        })
    }

    /// Visits scaled triangles that intersect the AABB. Box3D uses the separating
    /// axis theorem (SAT) to test each candidate triangle against the box.
    ///
    /// Return `false` from the visitor to stop traversal early.
    pub fn visit_triangles<F>(&self, bounds: Aabb, scale: impl Into<Vec3>, visitor: F) -> Result<()>
    where
        F: FnMut(MeshTriangleHit) -> bool,
    {
        callback_state::check_not_in_callback()?;
        {
            let bounds = bounds.validate()?;
            let scale = validate_mesh_scale(scale.into())?;
            let raw_mesh = ffi::b3Mesh {
                data: self.as_ptr(),
                scale: scale.into_raw(),
            };
            let owner_call_frame = callback_state::OwnerCallFrame::enter();
            let mut ctx = MeshTriangleQueryContext {
                visitor,
                state: LocalCallbackState::new(),
            };
            {
                let _call = self.inner()._foundation_lease.enter_call()?;
                unsafe {
                    ffi::b3QueryMesh(
                        &raw_mesh,
                        bounds.into_raw(),
                        Some(mesh_triangle_query_trampoline::<F>),
                        (&mut ctx as *mut MeshTriangleQueryContext<_>).cast(),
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
    pub(crate) fn as_ptr(&self) -> *const ffi::b3MeshData {
        self.inner().raw.as_ptr()
    }

    fn from_native(create: impl FnOnce() -> *mut ffi::b3MeshData) -> Result<Self> {
        create_native_owner(create)
            .map(|(raw, foundation_lease)| MeshDataInner {
                raw,
                _foundation_lease: foundation_lease,
                _not_send_sync: PhantomData,
            })
            .map(|inner| Self { inner: Some(inner) })
    }

    fn inner(&self) -> &MeshDataInner {
        self.inner
            .as_ref()
            .expect("live mesh always owns its complete inner")
    }
}

impl Drop for MeshData {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.take() {
            cleanup_local_owner(inner, MeshDataInner::destroy);
        }
    }
}

struct MeshTriangleQueryContext<F> {
    visitor: F,
    state: LocalCallbackState,
}

unsafe extern "C" fn mesh_triangle_query_trampoline<F>(
    a: ffi::b3Vec3,
    b: ffi::b3Vec3,
    c: ffi::b3Vec3,
    triangle_index: i32,
    context: *mut c_void,
) -> bool
where
    F: FnMut(MeshTriangleHit) -> bool,
{
    let ctx = unsafe { &mut *context.cast::<MeshTriangleQueryContext<F>>() };
    ctx.state.invoke(false, || {
        let hit = MeshTriangleHit {
            a: Vec3::from_raw(a),
            b: Vec3::from_raw(b),
            c: Vec3::from_raw(c),
            triangle_index,
        };
        (ctx.visitor)(hit)
    })
}

#[derive(Copy, Clone, Debug)]
/// Borrowed view of mesh data owned by another Box3D shape resource.
///
/// This type does not own native storage. It is tied to the `World` or
/// `Compound` borrow that produced it and becomes invalid if the owning shape,
/// compound, or resource-backed geometry is destroyed or replaced.
pub struct ShapeMesh<'a> {
    data: &'a ffi::b3MeshData,
    scale: Vec3,
}

impl<'a> ShapeMesh<'a> {
    #[inline]
    pub(crate) fn from_raw(raw: ffi::b3Mesh) -> Option<Self> {
        unsafe { raw.data.as_ref() }.map(|data| Self {
            data,
            scale: Vec3::from_raw(raw.scale),
        })
    }

    #[inline]
    /// Returns the scale applied to this mesh instance.
    pub const fn scale(&self) -> Vec3 {
        self.scale
    }

    #[inline]
    /// Returns the native byte count of the mesh data.
    pub const fn byte_count(&self) -> i32 {
        self.data.byteCount
    }

    #[inline]
    /// Returns Box3D's stable hash for the mesh data.
    pub const fn hash(&self) -> u64 {
        self.data.hash
    }

    #[inline]
    /// Returns the mesh local-space bounds.
    pub const fn bounds(&self) -> Aabb {
        Aabb::from_raw(self.data.bounds)
    }

    #[inline]
    /// Returns the mesh surface area.
    pub const fn surface_area(&self) -> f32 {
        self.data.surfaceArea
    }

    #[inline]
    /// Returns the height of the mesh acceleration tree.
    pub const fn tree_height(&self) -> i32 {
        self.data.treeHeight
    }

    #[inline]
    /// Returns the number of degenerate triangles found during cooking.
    pub const fn degenerate_count(&self) -> i32 {
        self.data.degenerateCount
    }

    #[inline]
    /// Returns the number of mesh vertices.
    pub const fn vertex_count(&self) -> i32 {
        self.data.vertexCount
    }

    #[inline]
    /// Returns the number of mesh triangles.
    pub const fn triangle_count(&self) -> i32 {
        self.data.triangleCount
    }

    #[inline]
    /// Returns the number of material slots referenced by the mesh.
    pub const fn material_count(&self) -> i32 {
        self.data.materialCount
    }
}
