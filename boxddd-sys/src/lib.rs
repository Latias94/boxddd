#![allow(non_camel_case_types)]
#![allow(non_snake_case)]
#![allow(non_upper_case_globals)]

/// Whether `boxddd-sys` was compiled with the `double-precision` feature (`BOX3D_DOUBLE_PRECISION`).
pub const COMPILED_DOUBLE_PRECISION: bool = cfg!(feature = "double-precision");

/// Whether `boxddd-sys` was compiled with the `validate` feature (`BOX3D_VALIDATE` without `NDEBUG`).
pub const COMPILED_VALIDATION_ENABLED: bool = cfg!(feature = "validate");

/// Whether `boxddd-sys` was compiled with the `disable-simd` feature (`BOX3D_DISABLE_SIMD`).
pub const COMPILED_SIMD_DISABLED: bool = cfg!(feature = "disable-simd");

pub mod ffi;

/// Native allocation strides, recording layout and engine limits. Lengths are
/// expressed in the current Box3D units. See [`native_abi`] for external builds.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct NativeAbi {
    pub body_size: usize,
    pub body_sim_size: usize,
    pub body_state_size: usize,
    pub shape_size: usize,
    pub aabb_size: usize,
    pub contact_size: usize,
    pub island_size: usize,
    pub tree_node_size: usize,
    pub set_item_size: usize,
    pub height_field_header_size: usize,
    pub mesh_header_size: usize,
    pub mesh_node_size: usize,
    pub recording_header_size: usize,
    pub recording_length_scale_offset: usize,
    pub tree_stack_size: u32,
    pub rec_magic: u32,
    pub rec_version_major: u16,
    pub rec_op_step: u8,
    pub rec_op_destroy_world: u8,
    pub max_manifold_points: u32,
    pub min_scale: f32,
    pub linear_slop: f32,
    pub speculative_distance: f32,
    /// Upper bound on the per-shape AABB margin (`B3_MAX_AABB_MARGIN`).
    pub aabb_margin: f32,
    pub huge: f32,
    pub compiled_validation: u8,
    pub compiled_double_precision: u8,
}

#[cfg(feature = "build-from-source")]
unsafe extern "C" {
    fn boxddd_sys_native_abi() -> NativeAbi;
}

/// Read the ABI from the same C build as Box3D.
///
/// External libraries lack the private probe. In that mode only precision,
/// manifold point count and length units are queried. Private sizes are
/// conservative allocation estimates for the pinned engine, and the remaining
/// values assume matching headers and features.
pub fn native_abi() -> NativeAbi {
    #[cfg(feature = "build-from-source")]
    unsafe {
        boxddd_sys_native_abi()
    }
    #[cfg(not(feature = "build-from-source"))]
    external_abi()
}

#[cfg(not(feature = "build-from-source"))]
fn external_abi() -> NativeAbi {
    let double = unsafe { ffi::b3IsDoublePrecision() };
    let units = unsafe { ffi::b3GetLengthUnitsPerMeter() };
    let linear_slop = 0.005 * units;
    NativeAbi {
        body_size: 128,
        body_sim_size: 320,
        body_state_size: 64,
        shape_size: 256,
        aabb_size: size_of::<ffi::b3AABB>(),
        contact_size: 256,
        island_size: 64,
        tree_node_size: size_of::<ffi::b3TreeNode>(),
        set_item_size: 16,
        height_field_header_size: size_of::<ffi::b3HeightFieldData>(),
        mesh_header_size: size_of::<ffi::b3MeshData>(),
        mesh_node_size: size_of::<ffi::b3MeshNode>(),
        recording_header_size: 48,
        recording_length_scale_offset: 12,
        tree_stack_size: 512,
        rec_magic: 0x4352_3342,
        rec_version_major: 9,
        rec_op_step: 0x80,
        rec_op_destroy_world: 0x01,
        max_manifold_points: unsafe { ffi::b3GetMaxManifoldPoints() } as u32,
        min_scale: ffi::B3_MIN_SCALE as f32,
        linear_slop,
        speculative_distance: 4.0 * linear_slop,
        aabb_margin: 0.05 * units,
        huge: if double { 1.0e9 } else { 1.0e5 } * units,
        compiled_validation: u8::from(COMPILED_VALIDATION_ENABLED),
        compiled_double_precision: u8::from(double),
    }
}

/// Create a world using the entry point for [`COMPILED_DOUBLE_PRECISION`].
///
/// # Safety
///
/// `def` must point to a valid, initialized Box3D world definition. Keep any
/// callback contexts alive for their use by the world, serialize access to the
/// global world table, and destroy the returned world exactly once if valid.
pub unsafe fn create_world(def: *const ffi::b3WorldDef) -> ffi::b3WorldId {
    #[cfg(feature = "double-precision")]
    unsafe {
        ffi::b3CreateWorldDoublePrecision(def)
    }
    #[cfg(not(feature = "double-precision"))]
    unsafe {
        ffi::b3CreateWorld(def)
    }
}
