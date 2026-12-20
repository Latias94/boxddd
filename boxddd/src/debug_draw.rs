use crate::core::foundation::ReplayLease;
use crate::core::{callback_state, validation};
use crate::error::Result;
use crate::shapes::ShapeType;
use crate::types::{Aabb, Plane, Pos, ShapeId, Transform, Vec3, WorldTransform};
use crate::world::World;
use crate::world::storage::CallbackProvenanceIndex;
use boxddd_sys::ffi;
use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_void};
use std::fmt;
use std::mem;
use std::slice;
use std::sync::Arc;

/// Packed Box3D debug color.
///
/// Box3D stores RGB in the low 24 bits and may use the high byte for a debug
/// material preset. Use [`HexColor::rgb_u32`] when only the visible color is
/// needed, and [`HexColor::raw_u32`] when preserving renderer metadata.
#[repr(transparent)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct HexColor(u32);

impl HexColor {
    /// Black.
    pub const BLACK: Self = Self::from_rgb_u32(0x000000);
    /// White.
    pub const WHITE: Self = Self::from_rgb_u32(0xffffff);
    /// Red.
    pub const RED: Self = Self::from_rgb_u32(0xff0000);
    /// Green.
    pub const GREEN: Self = Self::from_rgb_u32(0x00ff00);
    /// Blue.
    pub const BLUE: Self = Self::from_rgb_u32(0x0000ff);

    /// Creates a color from red, green, and blue components.
    #[inline]
    pub const fn from_rgb(red: u8, green: u8, blue: u8) -> Self {
        Self(((red as u32) << 16) | ((green as u32) << 8) | blue as u32)
    }

    /// Creates a color from a packed `0xRRGGBB` value.
    #[inline]
    pub const fn from_rgb_u32(rgb: u32) -> Self {
        Self(rgb & 0x00ff_ffff)
    }

    /// Creates a color from a raw Box3D debug color payload.
    #[inline]
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    /// Returns the full raw payload, including the high material byte.
    #[inline]
    pub const fn raw_u32(self) -> u32 {
        self.0
    }

    /// Returns this color as a packed `0xRRGGBB` value.
    #[inline]
    pub const fn rgb_u32(self) -> u32 {
        self.0 & 0x00ff_ffff
    }

    /// Returns the full raw Box3D color payload.
    #[inline]
    pub const fn into_raw(self) -> u32 {
        self.0
    }

    #[inline]
    fn from_ffi(raw: ffi::b3HexColor) -> Self {
        Self(raw)
    }
}

/// Stable typed handle for a persistent Box3D debug shape asset.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct DebugShapeHandle {
    /// Slot index owned by the debug shape store.
    pub index: u32,
    /// Generation used to reject stale renderer cache entries.
    pub generation: u32,
}

impl DebugShapeHandle {
    /// Creates a handle. Generation zero is reserved as invalid.
    #[inline]
    pub const fn new(index: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self { index, generation })
        }
    }

    /// Returns whether this handle is non-zero and usable as a renderer cache key.
    #[inline]
    pub const fn is_valid(self) -> bool {
        self.generation != 0
    }
}

/// Owned asset emitted when Box3D creates a persistent debug shape.
#[derive(Clone, Debug, PartialEq)]
pub struct DebugShapeAsset {
    /// Stable handle referenced by subsequent shape draw commands.
    pub handle: DebugShapeHandle,
    /// Box3D shape that produced this debug asset.
    pub shape_id: ShapeId,
    /// Box3D shape kind.
    pub shape_type: ShapeType,
    /// Owned renderer-agnostic geometry snapshot.
    pub geometry: Arc<DebugGeometry>,
}

/// Lifecycle event for persistent debug shape assets.
#[derive(Clone, Debug, PartialEq)]
pub enum DebugShapeEvent {
    /// A new renderer asset should be created or refreshed.
    Created(DebugShapeAsset),
    /// A previously emitted asset should be removed from renderer caches.
    Destroyed {
        /// Retired handle.
        handle: DebugShapeHandle,
    },
    /// The owning world has invalidated every debug handle.
    ClearAll,
}

/// Diagnostic captured while collecting a debug draw frame.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebugDrawDiagnostic {
    /// Human-readable message.
    pub message: String,
}

/// Face polygon copied from a convex hull.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Debug, PartialEq)]
pub struct DebugHullFace {
    /// Indices into [`DebugShapeGeometry::Hull::points`].
    pub indices: Vec<u32>,
    /// Local plane for the face.
    pub plane: Plane,
}

/// Owned triangle mesh snapshot used by mesh-like debug geometry.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Debug, PartialEq)]
pub struct DebugMesh {
    /// Local-space bounds.
    pub bounds: Aabb,
    /// Mesh vertices.
    pub vertices: Vec<Vec3>,
    /// Mesh triangles.
    pub triangles: Vec<DebugMeshTriangle>,
    /// Number of material slots stored by the source shape.
    pub material_count: i32,
}

/// Triangle copied from cooked mesh-like data.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DebugMeshTriangle {
    /// Indices into [`DebugMesh::vertices`].
    pub indices: [u32; 3],
    /// Optional per-triangle material index.
    pub material_index: Option<u8>,
}

/// Owned child geometry inside a compound debug shape.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Debug, PartialEq)]
pub struct DebugCompoundChild {
    /// Transform from compound-local space to child-local space.
    pub transform: Transform,
    /// Material indices reported by Box3D for this child.
    pub material_indices: Vec<u16>,
    /// Owned child geometry.
    pub geometry: DebugGeometry,
}

/// Renderer-agnostic owned geometry for persistent debug shapes.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Debug, PartialEq)]
pub enum DebugShapeGeometry {
    /// Sphere geometry in the shape's local space.
    Sphere {
        /// Local center.
        center: Vec3,
        /// Radius.
        radius: f32,
    },
    /// Capsule geometry in the shape's local space.
    Capsule {
        /// First local endpoint.
        center1: Vec3,
        /// Second local endpoint.
        center2: Vec3,
        /// Radius.
        radius: f32,
    },
    /// Convex hull geometry.
    Hull {
        /// Local-space bounds.
        aabb: Aabb,
        /// Hull points.
        points: Vec<Vec3>,
        /// Convex faces as point index polygons.
        faces: Vec<DebugHullFace>,
    },
    /// Cooked triangle mesh geometry.
    Mesh {
        /// Owned mesh data.
        mesh: DebugMesh,
        /// Per-shape scale.
        scale: Vec3,
    },
    /// Height-field data expanded into a mesh snapshot.
    HeightField {
        /// Owned mesh data.
        mesh: DebugMesh,
    },
    /// Compound geometry flattened into owned children.
    Compound {
        /// Flattened child shapes.
        children: Vec<DebugCompoundChild>,
    },
}

impl DebugShapeGeometry {
    /// Returns the Box3D shape type represented by this geometry.
    #[inline]
    pub const fn shape_type(&self) -> Option<ShapeType> {
        match self {
            Self::Sphere { .. } => Some(ShapeType::Sphere),
            Self::Capsule { .. } => Some(ShapeType::Capsule),
            Self::Hull { .. } => Some(ShapeType::Hull),
            Self::Mesh { .. } => Some(ShapeType::Mesh),
            Self::HeightField { .. } => Some(ShapeType::HeightField),
            Self::Compound { .. } => Some(ShapeType::Compound),
        }
    }
}

/// Debug draw command emitted for one frame.
///
/// Positions and transforms are in world coordinates. Geometry referenced by a
/// [`DebugShapeHandle`] is owned separately by the corresponding lifecycle asset and remains in the
/// shape's local space.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Debug, PartialEq)]
pub enum DebugDrawCommand {
    /// Draw a persistent shape asset.
    Shape {
        /// Optional persistent debug shape handle.
        handle: Option<DebugShapeHandle>,
        /// World transform of the shape.
        transform: WorldTransform,
        /// Shape color.
        color: HexColor,
    },
    /// Draw a line segment.
    Segment {
        /// First endpoint.
        p1: Pos,
        /// Second endpoint.
        p2: Pos,
        /// Segment color.
        color: HexColor,
    },
    /// Draw a transform basis.
    Transform(WorldTransform),
    /// Draw a point marker.
    Point {
        /// Point position.
        position: Pos,
        /// Point size in debug-draw units.
        size: f32,
        /// Point color.
        color: HexColor,
    },
    /// Draw a sphere.
    Sphere {
        /// Sphere center.
        center: Pos,
        /// Sphere radius.
        radius: f32,
        /// Sphere color.
        color: HexColor,
        /// Sphere alpha.
        alpha: f32,
    },
    /// Draw a capsule.
    Capsule {
        /// First capsule endpoint.
        p1: Pos,
        /// Second capsule endpoint.
        p2: Pos,
        /// Capsule radius.
        radius: f32,
        /// Capsule color.
        color: HexColor,
        /// Capsule alpha.
        alpha: f32,
    },
    /// Draw an AABB.
    Bounds {
        /// Bounds to draw.
        aabb: Aabb,
        /// Bounds color.
        color: HexColor,
    },
    /// Draw an oriented box.
    Box {
        /// Box half extents.
        extents: Vec3,
        /// Box world transform.
        transform: WorldTransform,
        /// Box color.
        color: HexColor,
    },
    /// Draw text.
    String {
        /// Text position.
        position: Pos,
        /// Text content.
        text: String,
        /// Text color.
        color: HexColor,
    },
}

/// Complete, owned data collected from one debug draw pass.
///
/// The frame contains no borrowed Box3D memory and may outlive the call that produced it. Apply
/// `events` to a renderer asset cache in order before consuming `commands`: a `Created` event may
/// introduce a handle used by a command in the same frame, `Destroyed` retires one cached asset,
/// and `ClearAll` invalidates the entire cache. Handles are scoped to the owning [`World`]; clear
/// the renderer cache when that world is dropped or replaced even if no later frame is collected.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DebugDrawFrame {
    /// Identity of the source store. Reset cached handles when this changes.
    pub store_id: u64,
    /// Last asset revision included in this frame.
    pub revision: u64,
    /// Persistent shape lifecycle events emitted since the previous drain.
    pub events: Vec<DebugShapeEvent>,
    /// Immediate draw commands for the current frame.
    pub commands: Vec<DebugDrawCommand>,
    /// Non-fatal diagnostics captured while copying debug shape data.
    pub diagnostics: Vec<DebugDrawDiagnostic>,
}

impl DebugDrawFrame {
    /// Clears all events, commands, and diagnostics while preserving capacity.
    pub fn clear(&mut self) {
        self.store_id = 0;
        self.revision = 0;
        self.events.clear();
        self.commands.clear();
        self.diagnostics.clear();
    }
}

/// Trait implemented by low-level debug draw sinks.
///
/// Most users should prefer [`World::debug_draw_frame`], which exposes a
/// lifecycle-correct, owned data model. Box3D invokes this sink synchronously
/// during [`World::debug_draw`] and never retains it. Callback positions and
/// transforms are in world coordinates; shift them into the renderer's camera
/// frame inside the sink when needed.
///
/// Sink methods run in Box3D callback context, so safe API reentry returns
/// [`crate::Error::InCallback`]. On unwind-capable targets, the first sink panic is
/// contained, later sink calls are suppressed, and [`World::debug_draw`]
/// returns [`crate::Error::CallbackPanicked`]. `panic=abort` targets cannot contain a
/// panic.
pub trait DebugDraw {
    /// Draws a persistent shape outline.
    fn draw_shape(
        &mut self,
        _handle: Option<DebugShapeHandle>,
        _transform: WorldTransform,
        _color: HexColor,
    ) {
    }

    /// Draws a line segment.
    fn draw_segment(&mut self, _p1: Pos, _p2: Pos, _color: HexColor) {}
    /// Draws a transform basis.
    fn draw_transform(&mut self, _transform: WorldTransform) {}
    /// Draws a point marker.
    fn draw_point(&mut self, _position: Pos, _size: f32, _color: HexColor) {}
    /// Draws a sphere.
    fn draw_sphere(&mut self, _center: Pos, _radius: f32, _color: HexColor, _alpha: f32) {}
    /// Draws a capsule.
    fn draw_capsule(&mut self, _p1: Pos, _p2: Pos, _radius: f32, _color: HexColor, _alpha: f32) {}
    /// Draws an AABB.
    fn draw_bounds(&mut self, _aabb: Aabb, _color: HexColor) {}
    /// Draws an oriented box.
    fn draw_box(&mut self, _extents: Vec3, _transform: WorldTransform, _color: HexColor) {}
    /// Draws text.
    fn draw_string(&mut self, _position: Pos, _text: &str, _color: HexColor) {}
}

/// Options passed to Box3D debug drawing.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Copy, Clone, Debug)]
pub struct DebugDrawOptions {
    /// Bounds limiting debug drawing.
    pub drawing_bounds: Aabb,
    /// Collision mask used by the query.
    pub mask_bits: u64,
    /// Scale applied to force visualizations.
    pub force_scale: f32,
    /// Scale applied to joint visualizations.
    pub joint_scale: f32,
    /// Whether shape outlines are drawn.
    pub draw_shapes: bool,
    /// Whether joints are drawn.
    pub draw_joints: bool,
    /// Whether joint extra details are drawn.
    pub draw_joint_extras: bool,
    /// Whether AABBs are drawn.
    pub draw_bounds: bool,
    /// Whether mass data is drawn.
    pub draw_mass: bool,
    /// Whether sleep information is drawn for dynamic and kinematic bodies.
    pub draw_sleep: bool,
    /// Whether body names are drawn.
    pub draw_body_names: bool,
    /// Whether contacts are drawn.
    pub draw_contacts: bool,
    /// Whether contact anchor A is drawn instead of contact anchor B.
    pub draw_anchor_a: bool,
    /// Whether graph-color debug coloring is drawn.
    pub draw_graph_colors: bool,
    /// Whether contact feature ids are drawn.
    pub draw_contact_features: bool,
    /// Whether contact normals are drawn.
    pub draw_contact_normals: bool,
    /// Whether contact forces are drawn.
    pub draw_contact_forces: bool,
    /// Whether solver islands are drawn.
    pub draw_islands: bool,
}

impl Default for DebugDrawOptions {
    fn default() -> Self {
        Self {
            drawing_bounds: Aabb {
                lower_bound: Vec3::new(-1.0e9, -1.0e9, -1.0e9),
                upper_bound: Vec3::new(1.0e9, 1.0e9, 1.0e9),
            },
            mask_bits: u64::MAX,
            force_scale: 1.0,
            joint_scale: 1.0,
            draw_shapes: true,
            draw_joints: true,
            draw_joint_extras: false,
            draw_bounds: false,
            draw_mass: false,
            draw_sleep: false,
            draw_body_names: false,
            draw_contacts: false,
            draw_anchor_a: false,
            draw_graph_colors: false,
            draw_contact_features: false,
            draw_contact_normals: false,
            draw_contact_forces: false,
            draw_islands: false,
        }
    }
}

pub(crate) struct DebugShapeRegistry {
    store_id: u64,
    inner: RefCell<DebugAssetData>,
    provenance: CallbackProvenanceIndex,
    failures: callback_state::CallbackInvocationSlot,
    first_failure: Cell<Option<callback_state::CallbackFailure>>,
    failure_generation: Cell<u64>,
    #[cfg(test)]
    panic_next_native_callback: Cell<bool>,
}

/// Shared geometry for renderers. Cloning an asset only increments a reference count.
pub type DebugGeometry = DebugShapeGeometry;

/// Read-only view of one world's persistent assets. Each operation borrows
/// the registry only for the duration of that operation.
pub struct DebugAssetStore<'a> {
    registry: &'a DebugShapeRegistry,
}

/// Live assets and their source cursor at the time of collection.
#[derive(Clone, Debug, PartialEq)]
pub struct DebugAssetSnapshot {
    /// Identity of the world-local store that owns these handles.
    pub store_id: u64,
    /// Revision at which the snapshot was taken.
    pub revision: u64,
    /// All assets live at that revision.
    pub assets: Vec<DebugShapeAsset>,
}

impl std::ops::Deref for DebugAssetSnapshot {
    type Target = Vec<DebugShapeAsset>;

    fn deref(&self) -> &Self::Target {
        &self.assets
    }
}

impl std::ops::DerefMut for DebugAssetSnapshot {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.assets
    }
}

impl IntoIterator for DebugAssetSnapshot {
    type Item = DebugShapeAsset;
    type IntoIter = std::vec::IntoIter<Self::Item>;

    fn into_iter(self) -> Self::IntoIter {
        self.assets.into_iter()
    }
}

#[derive(Default)]
struct DebugAssetData {
    revision: u64,
    frame_cursor: u64,
    slots: Vec<DebugShapeSlot>,
    free: Vec<usize>,
    history: std::collections::VecDeque<DebugShapeEvent>,
    history_geometry_bytes: usize,
    diagnostics: Vec<DebugDrawDiagnostic>,
    cleared: bool,
}

#[derive(Debug)]
struct DebugShapeSlot {
    generation: u32,
    asset: Option<DebugShapeAsset>,
}

impl fmt::Debug for DebugShapeRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let inner = self.inner.borrow();
        f.debug_struct("DebugShapeRegistry")
            .field("slots", &inner.slots.len())
            .field("free", &inner.free.len())
            .field("pending_events", &inner.history.len())
            .field("pending_diagnostics", &inner.diagnostics.len())
            .finish()
    }
}

#[derive(Copy, Clone, Debug)]
struct DebugShapeResource {
    handle: DebugShapeHandle,
}

impl DebugShapeRegistry {
    pub(crate) fn new(
        store_id: u64,
        provenance: CallbackProvenanceIndex,
        failures: callback_state::CallbackInvocationSlot,
    ) -> Self {
        Self {
            store_id,
            inner: RefCell::new(DebugAssetData::default()),
            provenance,
            failures,
            first_failure: Cell::new(None),
            failure_generation: Cell::new(0),
            #[cfg(test)]
            panic_next_native_callback: Cell::new(false),
        }
    }

    fn invoke_native_callback<R: Copy>(&self, fallback: R, callback: impl FnOnce() -> R) -> R {
        match callback_state::contain_panic(|| {
            let _guard = callback_state::CallbackGuard::enter();
            #[cfg(test)]
            if self.panic_next_native_callback.replace(false) {
                panic!("injected debug-shape callback panic");
            }
            callback()
        }) {
            Ok(value) => value,
            Err(_) => {
                self.record_callback_failure(callback_state::CallbackFailure::Panicked);
                fallback
            }
        }
    }

    fn record_callback_failure(&self, failure: callback_state::CallbackFailure) {
        if self.first_failure.get().is_none() {
            self.first_failure.set(Some(failure));
        }
        self.failure_generation
            .set(self.failure_generation.get().saturating_add(1));
        self.failures.record(failure);
    }

    pub(crate) fn is_poisoned(&self) -> bool {
        self.first_failure.get().is_some()
    }

    pub(crate) fn failure_generation(&self) -> u64 {
        self.failure_generation.get()
    }

    #[cfg(test)]
    fn panic_next_native_callback(&self) {
        self.panic_next_native_callback.set(true);
    }

    fn create_asset_handle(&self, raw: &ffi::b3DebugShape) -> Option<DebugShapeHandle> {
        let mut store = self.inner.borrow_mut();
        let snapshot = match unsafe { snapshot_debug_shape(raw, &self.provenance) } {
            Ok(snapshot) => snapshot,
            Err(message) => {
                store.diagnostics.push(DebugDrawDiagnostic {
                    message: message.to_owned(),
                });
                drop(store);
                self.record_callback_failure(callback_state::CallbackFailure::InvalidNativeInput);
                return None;
            }
        };
        let handle = store.alloc_handle();
        let asset = DebugShapeAsset {
            handle,
            shape_id: snapshot.shape_id,
            shape_type: snapshot.shape_type,
            geometry: Arc::new(snapshot.geometry),
        };
        store.slots[handle.index as usize].asset = Some(asset.clone());
        store.record(DebugShapeEvent::Created(asset));
        Some(handle)
    }

    fn create_native_resource(&self, raw: &ffi::b3DebugShape) -> *mut c_void {
        let Some(handle) = self.create_asset_handle(raw) else {
            return std::ptr::null_mut();
        };
        Box::into_raw(Box::new(DebugShapeResource { handle })) as *mut c_void
    }

    fn destroy_native_resource(&self, resource: DebugShapeResource) {
        let _ = self.destroy_handle(resource.handle);
    }

    fn destroy_handle(&self, handle: DebugShapeHandle) -> bool {
        let destroyed = self.inner.borrow_mut().destroy_handle(handle);
        if !destroyed {
            self.record_callback_failure(callback_state::CallbackFailure::InvalidNativeInput);
        }
        destroyed
    }

    pub(crate) fn drain_into(&self, frame: &mut DebugDrawFrame) {
        let mut store = self.inner.borrow_mut();
        frame.store_id = self.store_id;
        frame.revision = store.revision;
        store.append_changes(store.frame_cursor, &mut frame.events);
        store.frame_cursor = store.revision;
        frame.diagnostics.append(&mut store.diagnostics);
    }

    pub(crate) fn clear_all(&mut self) {
        let store = self.inner.get_mut();
        for slot in &mut store.slots {
            if slot.asset.take().is_some() {
                slot.generation = next_generation(slot.generation);
            }
        }
        let slot_len = store.slots.len();
        store.free.clear();
        store.free.extend(0..slot_len);
        store.history.clear();
        store.history_geometry_bytes = 0;
        store.diagnostics.clear();
        store.record(DebugShapeEvent::ClearAll);
        store.cleared = true;
    }
}

impl DebugAssetStore<'_> {
    /// Stable process-local identity. Discard the previous cursor and handles
    /// if a frame or snapshot comes from a different store.
    pub fn store_id(&self) -> u64 {
        self.registry.store_id
    }

    /// Cursor to retain after applying a snapshot or changes from this store.
    pub fn revision(&self) -> u64 {
        self.registry.inner.borrow().revision
    }

    /// All live assets, including those created before the last draw.
    pub fn snapshot(&self) -> DebugAssetSnapshot {
        let store = self.registry.inner.borrow();
        DebugAssetSnapshot {
            store_id: self.store_id(),
            revision: store.revision,
            assets: store
                .slots
                .iter()
                .filter_map(|slot| slot.asset.clone())
                .collect(),
        }
    }

    /// Ordered changes after `revision`. Expired or future cursors receive a
    /// `ClearAll` followed by a complete snapshot, so recovery is lossless.
    pub fn changes_since(&self, revision: u64) -> Vec<DebugShapeEvent> {
        let mut events = Vec::new();
        self.registry
            .inner
            .borrow()
            .append_changes(revision, &mut events);
        events
    }
}

const MAX_HISTORY_GEOMETRY_BYTES: usize = 64 * 1024 * 1024;

impl DebugShapeGeometry {
    fn heap_bytes(&self) -> usize {
        fn bytes<T>(values: &Vec<T>) -> usize {
            values.capacity() * size_of::<T>()
        }
        match self {
            Self::Sphere { .. } | Self::Capsule { .. } => 0,
            Self::Hull { points, faces, .. } => {
                bytes(points)
                    + bytes(faces)
                    + faces.iter().map(|face| bytes(&face.indices)).sum::<usize>()
            }
            Self::Mesh { mesh, .. } | Self::HeightField { mesh } => {
                bytes(&mesh.vertices) + bytes(&mesh.triangles)
            }
            Self::Compound { children } => {
                bytes(children)
                    + children
                        .iter()
                        .map(|child| bytes(&child.material_indices) + child.geometry.heap_bytes())
                        .sum::<usize>()
            }
        }
    }
}

impl DebugShapeEvent {
    fn geometry_bytes(&self) -> usize {
        match self {
            Self::Created(asset) => size_of::<DebugGeometry>() + asset.geometry.heap_bytes(),
            _ => 0,
        }
    }
}

impl DebugAssetData {
    fn append_changes(&self, revision: u64, out: &mut Vec<DebugShapeEvent>) {
        if let Some(count) = self
            .revision
            .checked_sub(revision)
            .filter(|&count| count <= self.history.len() as u64)
        {
            out.extend(
                self.history
                    .range(self.history.len() - count as usize..)
                    .cloned(),
            );
        } else {
            out.push(DebugShapeEvent::ClearAll);
            out.extend(
                self.slots
                    .iter()
                    .filter_map(|slot| slot.asset.clone())
                    .map(DebugShapeEvent::Created),
            );
        }
    }
    fn record(&mut self, event: DebugShapeEvent) {
        self.revision = self
            .revision
            .checked_add(1)
            .expect("debug revision exhausted");
        if self.history.len() == 1024
            && let Some(old) = self.history.pop_front()
        {
            self.history_geometry_bytes -= old.geometry_bytes();
        }
        self.history_geometry_bytes += event.geometry_bytes();
        if self.history_geometry_bytes > MAX_HISTORY_GEOMETRY_BYTES {
            // The revision gap makes append_changes send ClearAll and live assets.
            self.history.clear();
            self.history_geometry_bytes = 0;
        } else {
            self.history.push_back(event);
        }
    }

    fn alloc_handle(&mut self) -> DebugShapeHandle {
        self.cleared = false;
        if let Some(index) = self.free.pop() {
            let generation = self.slots[index].generation;
            DebugShapeHandle {
                index: index as u32,
                generation,
            }
        } else {
            let index = self.slots.len();
            self.slots.push(DebugShapeSlot {
                generation: 1,
                asset: None,
            });
            DebugShapeHandle {
                index: index as u32,
                generation: 1,
            }
        }
    }

    fn destroy_handle(&mut self, handle: DebugShapeHandle) -> bool {
        let Some(slot) = self.slots.get_mut(handle.index as usize) else {
            self.diagnostics.push(DebugDrawDiagnostic {
                message: "debug shape destroy referenced an unknown handle".to_owned(),
            });
            return false;
        };
        if slot.generation != handle.generation || slot.asset.is_none() {
            if self.cleared {
                return true;
            }
            self.diagnostics.push(DebugDrawDiagnostic {
                message: "debug shape destroy referenced a stale handle".to_owned(),
            });
            return false;
        }

        slot.asset = None;
        slot.generation = next_generation(slot.generation);
        self.record(DebugShapeEvent::Destroyed { handle });
        self.free.push(handle.index as usize);
        true
    }
}

#[inline]
const fn next_generation(current: u32) -> u32 {
    let next = current.wrapping_add(1);
    if next == 0 { 1 } else { next }
}

pub(crate) unsafe extern "C" fn create_debug_shape(
    debug_shape: *const ffi::b3DebugShape,
    user_context: *mut c_void,
) -> *mut c_void {
    if user_context.is_null() {
        return std::ptr::null_mut();
    }
    let registry = unsafe { &*(user_context as *const DebugShapeRegistry) };
    registry.invoke_native_callback(std::ptr::null_mut(), || {
        let Some(debug_shape) = (unsafe { debug_shape.as_ref() }) else {
            registry.record_callback_failure(callback_state::CallbackFailure::InvalidNativeInput);
            return std::ptr::null_mut();
        };
        registry.create_native_resource(debug_shape)
    })
}

pub(crate) unsafe extern "C" fn destroy_debug_shape(
    user_shape: *mut c_void,
    user_context: *mut c_void,
) {
    if user_shape.is_null() {
        return;
    }
    if !user_context.is_null() {
        let registry = unsafe { &*(user_context as *const DebugShapeRegistry) };
        registry.invoke_native_callback((), || {
            let resource = unsafe { *Box::from_raw(user_shape as *mut DebugShapeResource) };
            registry.destroy_native_resource(resource);
        });
    } else {
        let _ = callback_state::contain_panic(|| {
            let _guard = callback_state::CallbackGuard::enter();
            drop(unsafe { Box::from_raw(user_shape as *mut DebugShapeResource) });
        });
    }
}

struct DebugShapeSnapshot {
    shape_id: ShapeId,
    shape_type: ShapeType,
    geometry: DebugShapeGeometry,
}

type SnapshotResult<T> = std::result::Result<T, &'static str>;

unsafe fn snapshot_debug_shape(
    raw: &ffi::b3DebugShape,
    provenance: &CallbackProvenanceIndex,
) -> SnapshotResult<DebugShapeSnapshot> {
    let shape_type = ShapeType::from_raw(raw.type_).ok_or("debug shape has unknown shape type")?;
    let geometry = unsafe {
        match shape_type {
            ShapeType::Sphere => snapshot_sphere_ptr(raw.__bindgen_anon_1.sphere)?,
            ShapeType::Capsule => snapshot_capsule_ptr(raw.__bindgen_anon_1.capsule)?,
            ShapeType::Hull => snapshot_hull_ptr(raw.__bindgen_anon_1.hull)?,
            ShapeType::Mesh => snapshot_mesh_ptr(raw.__bindgen_anon_1.mesh)?,
            ShapeType::HeightField => snapshot_height_field_ptr(raw.__bindgen_anon_1.heightField)?,
            ShapeType::Compound => snapshot_compound_ptr(raw.__bindgen_anon_1.compound)?,
        }
    };
    let shape_id = provenance
        .resolve_shape(raw.shapeId)
        .ok_or("debug shape referenced an unknown shape")?;
    Ok(DebugShapeSnapshot {
        shape_id,
        shape_type,
        geometry,
    })
}

unsafe fn snapshot_child_shape(raw: ffi::b3ChildShape) -> SnapshotResult<DebugShapeGeometry> {
    unsafe {
        match ShapeType::from_raw(raw.type_).ok_or("compound child has unknown shape type")? {
            ShapeType::Sphere => Ok(snapshot_sphere(raw.__bindgen_anon_1.sphere)),
            ShapeType::Capsule => Ok(snapshot_capsule(raw.__bindgen_anon_1.capsule)),
            ShapeType::Hull => snapshot_hull_ptr(raw.__bindgen_anon_1.hull),
            ShapeType::Mesh => {
                let mesh = raw.__bindgen_anon_1.mesh;
                snapshot_mesh(&mesh)
            }
            ShapeType::Compound => Err("nested compound debug child is not supported by Box3D"),
            ShapeType::HeightField => Err("height-field debug child is not supported by Box3D"),
        }
    }
}

unsafe fn snapshot_sphere_ptr(ptr: *const ffi::b3Sphere) -> SnapshotResult<DebugShapeGeometry> {
    let sphere = unsafe { ptr.as_ref() }.ok_or("debug sphere pointer was null")?;
    Ok(snapshot_sphere(*sphere))
}

fn snapshot_sphere(raw: ffi::b3Sphere) -> DebugShapeGeometry {
    DebugShapeGeometry::Sphere {
        center: Vec3::from_raw(raw.center),
        radius: raw.radius,
    }
}

unsafe fn snapshot_capsule_ptr(ptr: *const ffi::b3Capsule) -> SnapshotResult<DebugShapeGeometry> {
    let capsule = unsafe { ptr.as_ref() }.ok_or("debug capsule pointer was null")?;
    Ok(snapshot_capsule(*capsule))
}

fn snapshot_capsule(raw: ffi::b3Capsule) -> DebugShapeGeometry {
    DebugShapeGeometry::Capsule {
        center1: Vec3::from_raw(raw.center1),
        center2: Vec3::from_raw(raw.center2),
        radius: raw.radius,
    }
}

unsafe fn snapshot_hull_ptr(ptr: *const ffi::b3HullData) -> SnapshotResult<DebugShapeGeometry> {
    let hull = unsafe { ptr.as_ref() }.ok_or("debug hull pointer was null")?;
    unsafe { snapshot_hull(hull) }
}

unsafe fn snapshot_hull(hull: &ffi::b3HullData) -> SnapshotResult<DebugShapeGeometry> {
    let points = unsafe {
        trailing_slice::<ffi::b3Vec3>(
            hull as *const _ as *const u8,
            hull.byteCount,
            hull.pointOffset,
            hull.vertexCount,
        )?
    }
    .iter()
    .copied()
    .map(Vec3::from_raw)
    .collect();
    let edges = unsafe {
        trailing_slice::<ffi::b3HullHalfEdge>(
            hull as *const _ as *const u8,
            hull.byteCount,
            hull.edgeOffset,
            hull.edgeCount,
        )?
    };
    let raw_faces = unsafe {
        trailing_slice::<ffi::b3HullFace>(
            hull as *const _ as *const u8,
            hull.byteCount,
            hull.faceOffset,
            hull.faceCount,
        )?
    };
    let planes = unsafe {
        trailing_slice::<ffi::b3Plane>(
            hull as *const _ as *const u8,
            hull.byteCount,
            hull.planeOffset,
            hull.faceCount,
        )?
    };

    let mut faces = Vec::with_capacity(raw_faces.len());
    for (face, plane) in raw_faces.iter().zip(planes) {
        let start = face.edge as usize;
        if start >= edges.len() {
            return Err("debug hull face edge index was out of range");
        }
        let mut indices = Vec::new();
        let mut edge_index = start;
        for _ in 0..=edges.len() {
            let edge = edges
                .get(edge_index)
                .ok_or("debug hull edge index was out of range")?;
            indices.push(edge.origin as u32);
            edge_index = edge.next as usize;
            if edge_index == start {
                break;
            }
        }
        if edge_index != start {
            return Err("debug hull face did not form a closed loop");
        }
        faces.push(DebugHullFace {
            indices,
            plane: Plane::from_raw(*plane),
        });
    }

    Ok(DebugShapeGeometry::Hull {
        aabb: Aabb::from_raw(hull.aabb),
        points,
        faces,
    })
}

unsafe fn snapshot_mesh_ptr(ptr: *const ffi::b3Mesh) -> SnapshotResult<DebugShapeGeometry> {
    let mesh = unsafe { ptr.as_ref() }.ok_or("debug mesh pointer was null")?;
    unsafe { snapshot_mesh(mesh) }
}

unsafe fn snapshot_mesh(mesh: &ffi::b3Mesh) -> SnapshotResult<DebugShapeGeometry> {
    let data = unsafe { mesh.data.as_ref() }.ok_or("debug mesh data pointer was null")?;
    let raw_vertices = unsafe {
        trailing_slice::<ffi::b3Vec3>(
            data as *const _ as *const u8,
            data.byteCount,
            data.vertexOffset,
            data.vertexCount,
        )?
    };
    let raw_triangles = unsafe {
        trailing_slice::<ffi::b3MeshTriangle>(
            data as *const _ as *const u8,
            data.byteCount,
            data.triangleOffset,
            data.triangleCount,
        )?
    };
    let raw_material_indices = if data.materialOffset == 0 {
        &[]
    } else {
        unsafe {
            trailing_slice::<u8>(
                data as *const _ as *const u8,
                data.byteCount,
                data.materialOffset,
                data.triangleCount,
            )?
        }
    };

    let vertices: Vec<_> = raw_vertices.iter().copied().map(Vec3::from_raw).collect();
    let mut triangles = Vec::with_capacity(raw_triangles.len());
    for (index, triangle) in raw_triangles.iter().enumerate() {
        let indices = [triangle.index1, triangle.index2, triangle.index3];
        if indices
            .iter()
            .any(|index| *index < 0 || *index as usize >= vertices.len())
        {
            return Err("debug mesh triangle index was out of range");
        }
        triangles.push(DebugMeshTriangle {
            indices: [indices[0] as u32, indices[1] as u32, indices[2] as u32],
            material_index: raw_material_indices.get(index).copied(),
        });
    }

    Ok(DebugShapeGeometry::Mesh {
        mesh: DebugMesh {
            bounds: Aabb::from_raw(data.bounds),
            vertices,
            triangles,
            material_count: data.materialCount,
        },
        scale: Vec3::from_raw(mesh.scale),
    })
}

unsafe fn snapshot_height_field_ptr(
    ptr: *const ffi::b3HeightFieldData,
) -> SnapshotResult<DebugShapeGeometry> {
    let height_field = unsafe { ptr.as_ref() }.ok_or("debug height-field pointer was null")?;
    unsafe { snapshot_height_field(height_field) }
}

unsafe fn snapshot_height_field(
    height_field: &ffi::b3HeightFieldData,
) -> SnapshotResult<DebugShapeGeometry> {
    let sample_count = checked_grid_count(height_field.rowCount, height_field.columnCount)?;
    let cell_count = checked_grid_count(height_field.rowCount - 1, height_field.columnCount - 1)?;
    let triangle_count = cell_count
        .checked_mul(2)
        .ok_or("debug height-field triangle count overflowed")?;
    let compressed_heights = unsafe {
        trailing_slice::<u16>(
            height_field as *const _ as *const u8,
            height_field.byteCount,
            height_field.heightsOffset,
            sample_count as i32,
        )?
    };
    let material_indices = unsafe {
        trailing_slice::<u8>(
            height_field as *const _ as *const u8,
            height_field.byteCount,
            height_field.materialOffset,
            cell_count as i32,
        )?
    };

    let mut vertices = Vec::with_capacity(sample_count);
    for row in 0..height_field.rowCount {
        for column in 0..height_field.columnCount {
            let index = (row * height_field.columnCount + column) as usize;
            let height = height_field.minHeight
                + height_field.heightScale * compressed_heights[index] as f32;
            vertices.push(Vec3::new(
                column as f32 * height_field.scale.x,
                height * height_field.scale.y,
                row as f32 * height_field.scale.z,
            ));
        }
    }

    let mut triangles = Vec::with_capacity(triangle_count);
    for row in 0..height_field.rowCount - 1 {
        for column in 0..height_field.columnCount - 1 {
            let cell_index = (row * (height_field.columnCount - 1) + column) as usize;
            let material_index = material_indices
                .get(cell_index)
                .copied()
                .ok_or("debug height-field material index was out of range")?;
            if material_index == ffi::B3_HEIGHT_FIELD_HOLE as u8 {
                continue;
            }
            let index11 = (row * height_field.columnCount + column) as u32;
            let index12 = index11 + 1;
            let index21 = ((row + 1) * height_field.columnCount + column) as u32;
            let index22 = index21 + 1;
            let first = if height_field.clockwise != 0 {
                [index11, index12, index21]
            } else {
                [index11, index21, index12]
            };
            let second = if height_field.clockwise != 0 {
                [index22, index21, index12]
            } else {
                [index22, index12, index21]
            };
            triangles.push(DebugMeshTriangle {
                indices: first,
                material_index: Some(material_index),
            });
            triangles.push(DebugMeshTriangle {
                indices: second,
                material_index: Some(material_index),
            });
        }
    }

    Ok(DebugShapeGeometry::HeightField {
        mesh: DebugMesh {
            bounds: Aabb::from_raw(height_field.aabb),
            vertices,
            triangles,
            material_count: 256,
        },
    })
}

unsafe fn snapshot_compound_ptr(
    ptr: *const ffi::b3CompoundData,
) -> SnapshotResult<DebugShapeGeometry> {
    let compound = unsafe { ptr.as_ref() }.ok_or("debug compound pointer was null")?;
    let total = compound
        .capsuleCount
        .checked_add(compound.hullCount)
        .and_then(|count| count.checked_add(compound.meshCount))
        .and_then(|count| count.checked_add(compound.sphereCount))
        .ok_or("debug compound child count overflowed")?;
    if total < 0 {
        return Err("debug compound child count was negative");
    }

    let mut children = Vec::with_capacity(total as usize);
    for index in 0..total {
        let child = unsafe { ffi::b3GetCompoundChild(compound, index) };
        if child.materialIndices.is_null()
            || !(1..=crate::MAX_COMPOUND_MESH_MATERIALS as i32).contains(&child.materialCount)
        {
            return Err("invalid compound material table");
        }
        children.push(DebugCompoundChild {
            transform: Transform::from_raw(child.transform),
            material_indices: unsafe {
                slice::from_raw_parts(child.materialIndices, child.materialCount as usize)
            }
            .to_vec(),
            geometry: unsafe { snapshot_child_shape(child)? },
        });
    }
    Ok(DebugShapeGeometry::Compound { children })
}

fn checked_grid_count(rows: i32, columns: i32) -> SnapshotResult<usize> {
    if rows <= 0 || columns <= 0 {
        return Err("debug height-field dimensions were invalid");
    }
    (rows as usize)
        .checked_mul(columns as usize)
        .ok_or("debug height-field dimensions overflowed")
}

unsafe fn trailing_slice<'a, T>(
    base: *const u8,
    byte_count: i32,
    offset: i32,
    count: i32,
) -> SnapshotResult<&'a [T]> {
    if base.is_null() || byte_count <= 0 || offset <= 0 || count < 0 {
        return Err("debug shape trailing storage was invalid");
    }
    let start = offset as usize;
    let len = count as usize;
    let bytes = len
        .checked_mul(mem::size_of::<T>())
        .ok_or("debug shape trailing storage length overflowed")?;
    let end = start
        .checked_add(bytes)
        .ok_or("debug shape trailing storage end overflowed")?;
    if end > byte_count as usize {
        return Err("debug shape trailing storage exceeded its allocation");
    }
    let ptr = unsafe { base.add(start) as *const T };
    Ok(unsafe { slice::from_raw_parts(ptr, len) })
}

struct DebugDrawContext<'a> {
    drawer: &'a mut dyn DebugDraw,
    state: callback_state::LocalCallbackState,
}

fn run_debug_draw_callback<R: Copy>(
    context: &mut DebugDrawContext<'_>,
    default: R,
    callback: impl FnOnce(&mut dyn DebugDraw) -> R,
) -> R {
    let DebugDrawContext { drawer, state } = context;
    state.invoke(default, || callback(*drawer))
}

fn debug_shape_handle_from_user_shape(user_shape: *mut c_void) -> Option<DebugShapeHandle> {
    if user_shape.is_null() {
        None
    } else {
        Some(unsafe { (*(user_shape as *const DebugShapeResource)).handle })
    }
}

fn apply_options(draw: &mut ffi::b3DebugDraw, options: DebugDrawOptions, context: *mut c_void) {
    draw.drawingBounds = options.drawing_bounds.into_raw();
    draw.forceScale = options.force_scale;
    draw.jointScale = options.joint_scale;
    draw.drawShapes = options.draw_shapes;
    draw.drawJoints = options.draw_joints;
    draw.drawJointExtras = options.draw_joint_extras;
    draw.drawBounds = options.draw_bounds;
    draw.drawMass = options.draw_mass;
    draw.drawSleep = options.draw_sleep;
    draw.drawBodyNames = options.draw_body_names;
    draw.drawContacts = options.draw_contacts;
    draw.drawAnchorA = options.draw_anchor_a;
    draw.drawGraphColors = options.draw_graph_colors;
    draw.drawContactFeatures = options.draw_contact_features;
    draw.drawContactNormals = options.draw_contact_normals;
    draw.drawContactForces = options.draw_contact_forces;
    draw.drawIslands = options.draw_islands;
    draw.context = context;
}

pub(crate) struct CollectDebugDraw<'a> {
    commands: &'a mut Vec<DebugDrawCommand>,
    len: usize,
}

impl<'a> CollectDebugDraw<'a> {
    pub(crate) fn new(commands: &'a mut Vec<DebugDrawCommand>) -> Self {
        Self { commands, len: 0 }
    }

    pub(crate) fn appending(commands: &'a mut Vec<DebugDrawCommand>) -> Self {
        Self {
            len: commands.len(),
            commands,
        }
    }

    pub(crate) fn finish(self) {
        self.commands.truncate(self.len);
    }

    fn replace_or_push(&mut self, command: DebugDrawCommand) {
        if let Some(slot) = self.commands.get_mut(self.len) {
            *slot = command;
        } else {
            self.commands.push(command);
        }
        self.len += 1;
    }
}

impl DebugDraw for CollectDebugDraw<'_> {
    fn draw_shape(
        &mut self,
        handle: Option<DebugShapeHandle>,
        transform: WorldTransform,
        color: HexColor,
    ) {
        self.replace_or_push(DebugDrawCommand::Shape {
            handle,
            transform,
            color,
        });
    }

    fn draw_segment(&mut self, p1: Pos, p2: Pos, color: HexColor) {
        self.replace_or_push(DebugDrawCommand::Segment { p1, p2, color });
    }

    fn draw_transform(&mut self, transform: WorldTransform) {
        self.replace_or_push(DebugDrawCommand::Transform(transform));
    }

    fn draw_point(&mut self, position: Pos, size: f32, color: HexColor) {
        self.replace_or_push(DebugDrawCommand::Point {
            position,
            size,
            color,
        });
    }

    fn draw_sphere(&mut self, center: Pos, radius: f32, color: HexColor, alpha: f32) {
        self.replace_or_push(DebugDrawCommand::Sphere {
            center,
            radius,
            color,
            alpha,
        });
    }

    fn draw_capsule(&mut self, p1: Pos, p2: Pos, radius: f32, color: HexColor, alpha: f32) {
        self.replace_or_push(DebugDrawCommand::Capsule {
            p1,
            p2,
            radius,
            color,
            alpha,
        });
    }

    fn draw_bounds(&mut self, aabb: Aabb, color: HexColor) {
        self.replace_or_push(DebugDrawCommand::Bounds { aabb, color });
    }

    fn draw_box(&mut self, extents: Vec3, transform: WorldTransform, color: HexColor) {
        self.replace_or_push(DebugDrawCommand::Box {
            extents,
            transform,
            color,
        });
    }

    fn draw_string(&mut self, position: Pos, text: &str, color: HexColor) {
        match self.commands.get_mut(self.len) {
            Some(DebugDrawCommand::String {
                position: stored_position,
                text: stored_text,
                color: stored_color,
            }) => {
                *stored_position = position;
                stored_text.clear();
                stored_text.push_str(text);
                *stored_color = color;
                self.len += 1;
            }
            _ => self.replace_or_push(DebugDrawCommand::String {
                position,
                text: text.to_owned(),
                color,
            }),
        }
    }
}

unsafe extern "C" fn draw_shape(
    user_shape: *mut c_void,
    transform: ffi::b3WorldTransform,
    color: ffi::b3HexColor,
    context: *mut c_void,
) {
    if context.is_null() {
        return;
    }
    let context = unsafe { &mut *(context as *mut DebugDrawContext<'_>) };
    run_debug_draw_callback(context, (), |drawer| {
        drawer.draw_shape(
            debug_shape_handle_from_user_shape(user_shape),
            WorldTransform::from_raw(transform),
            HexColor::from_ffi(color),
        );
    });
}

unsafe extern "C" fn draw_segment(
    p1: ffi::b3Pos,
    p2: ffi::b3Pos,
    color: ffi::b3HexColor,
    context: *mut c_void,
) {
    if context.is_null() {
        return;
    }
    let context = unsafe { &mut *(context as *mut DebugDrawContext<'_>) };
    run_debug_draw_callback(context, (), |drawer| {
        drawer.draw_segment(
            Pos::from_raw(p1),
            Pos::from_raw(p2),
            HexColor::from_ffi(color),
        );
    });
}

unsafe extern "C" fn draw_transform(transform: ffi::b3WorldTransform, context: *mut c_void) {
    if context.is_null() {
        return;
    }
    let context = unsafe { &mut *(context as *mut DebugDrawContext<'_>) };
    run_debug_draw_callback(context, (), |drawer| {
        drawer.draw_transform(WorldTransform::from_raw(transform));
    });
}

unsafe extern "C" fn draw_point(
    position: ffi::b3Pos,
    size: f32,
    color: ffi::b3HexColor,
    context: *mut c_void,
) {
    if context.is_null() {
        return;
    }
    let context = unsafe { &mut *(context as *mut DebugDrawContext<'_>) };
    run_debug_draw_callback(context, (), |drawer| {
        drawer.draw_point(Pos::from_raw(position), size, HexColor::from_ffi(color));
    });
}

unsafe extern "C" fn draw_sphere(
    center: ffi::b3Pos,
    radius: f32,
    color: ffi::b3HexColor,
    alpha: f32,
    context: *mut c_void,
) {
    if context.is_null() {
        return;
    }
    let context = unsafe { &mut *(context as *mut DebugDrawContext<'_>) };
    run_debug_draw_callback(context, (), |drawer| {
        drawer.draw_sphere(
            Pos::from_raw(center),
            radius,
            HexColor::from_ffi(color),
            alpha,
        );
    });
}

unsafe extern "C" fn draw_capsule(
    p1: ffi::b3Pos,
    p2: ffi::b3Pos,
    radius: f32,
    color: ffi::b3HexColor,
    alpha: f32,
    context: *mut c_void,
) {
    if context.is_null() {
        return;
    }
    let context = unsafe { &mut *(context as *mut DebugDrawContext<'_>) };
    run_debug_draw_callback(context, (), |drawer| {
        drawer.draw_capsule(
            Pos::from_raw(p1),
            Pos::from_raw(p2),
            radius,
            HexColor::from_ffi(color),
            alpha,
        );
    });
}

unsafe extern "C" fn draw_bounds(aabb: ffi::b3AABB, color: ffi::b3HexColor, context: *mut c_void) {
    if context.is_null() {
        return;
    }
    let context = unsafe { &mut *(context as *mut DebugDrawContext<'_>) };
    run_debug_draw_callback(context, (), |drawer| {
        drawer.draw_bounds(Aabb::from_raw(aabb), HexColor::from_ffi(color));
    });
}

unsafe extern "C" fn draw_box(
    extents: ffi::b3Vec3,
    transform: ffi::b3WorldTransform,
    color: ffi::b3HexColor,
    context: *mut c_void,
) {
    if context.is_null() {
        return;
    }
    let context = unsafe { &mut *(context as *mut DebugDrawContext<'_>) };
    run_debug_draw_callback(context, (), |drawer| {
        drawer.draw_box(
            Vec3::from_raw(extents),
            WorldTransform::from_raw(transform),
            HexColor::from_ffi(color),
        );
    });
}

unsafe extern "C" fn draw_string(
    position: ffi::b3Pos,
    text: *const std::ffi::c_char,
    color: ffi::b3HexColor,
    context: *mut c_void,
) {
    if context.is_null() || text.is_null() {
        return;
    }
    let context = unsafe { &mut *(context as *mut DebugDrawContext<'_>) };
    run_debug_draw_callback(context, (), |drawer| {
        let text = unsafe { CStr::from_ptr(text) }.to_string_lossy();
        drawer.draw_string(Pos::from_raw(position), &text, HexColor::from_ffi(color));
    });
}

pub(crate) fn with_debug_draw(
    drawer: &mut dyn DebugDraw,
    options: DebugDrawOptions,
    invoke: impl FnOnce(&mut ffi::b3DebugDraw) -> Result<()>,
) -> Result<()> {
    callback_state::check_not_in_callback()?;
    with_debug_draw_context(drawer, options, invoke)
}

pub(crate) fn with_replay_debug_draw(
    drawer: &mut dyn DebugDraw,
    options: DebugDrawOptions,
    lease: &ReplayLease,
    invoke: impl FnOnce(&mut ffi::b3DebugDraw) -> Result<()>,
) -> Result<()> {
    callback_state::check_not_in_callback()?;
    {
        let _call = lease.enter_call()?;
        with_debug_draw_context(drawer, options, invoke)
    }
}

fn with_debug_draw_context(
    drawer: &mut dyn DebugDraw,
    options: DebugDrawOptions,
    invoke: impl FnOnce(&mut ffi::b3DebugDraw) -> Result<()>,
) -> Result<()> {
    validate_options(options)?;
    let owner_call_frame = callback_state::OwnerCallFrame::enter();
    let result = {
        let mut context = DebugDrawContext {
            drawer,
            state: callback_state::LocalCallbackState::new(),
        };
        let mut draw = unsafe { ffi::b3DefaultDebugDraw() };
        draw.DrawShapeFcn = Some(draw_shape);
        draw.DrawSegmentFcn = Some(draw_segment);
        draw.DrawTransformFcn = Some(draw_transform);
        draw.DrawPointFcn = Some(draw_point);
        draw.DrawSphereFcn = Some(draw_sphere);
        draw.DrawCapsuleFcn = Some(draw_capsule);
        draw.DrawBoundsFcn = Some(draw_bounds);
        draw.DrawBoxFcn = Some(draw_box);
        draw.DrawStringFcn = Some(draw_string);
        apply_options(&mut draw, options, &mut context as *mut _ as *mut c_void);

        let native_result = invoke(&mut draw);
        let callback_result = context.state.drain();
        native_result.and(callback_result)
    };
    drop(owner_call_frame);
    result
}

fn validate_options(options: DebugDrawOptions) -> Result<()> {
    validation::finite("debug_draw.force_scale", options.force_scale)?;
    validation::finite("debug_draw.joint_scale", options.joint_scale)?;
    options.drawing_bounds.validate()?;
    Ok(())
}

impl World {
    /// Borrows the per-world asset store after drawing. Each renderer can track
    /// its own cursor independently from the frame events.
    ///
    /// ```
    /// # use boxddd::{DebugShapeEvent, Foundation};
    /// # let f = Foundation::initialize_default()?;
    /// # let mut world = f.create_world(f.world_def())?;
    /// # let mut cache = std::collections::HashMap::new();
    /// # let mut revision = 0;
    /// # let mut store_id = 0;
    /// let frame = world.debug_draw_frame(Default::default())?;
    /// let assets = world.debug_assets();
    /// if assets.store_id() != store_id {
    ///     cache.clear();
    ///     store_id = assets.store_id();
    ///     for asset in assets.snapshot() {
    ///         cache.insert(asset.handle, asset.geometry);
    ///     }
    /// } else {
    ///     for change in assets.changes_since(revision) {
    ///         match change {
    ///             DebugShapeEvent::Created(asset) => { cache.insert(asset.handle, asset.geometry); }
    ///             DebugShapeEvent::Destroyed { handle } => { cache.remove(&handle); }
    ///             DebugShapeEvent::ClearAll => cache.clear(),
    ///         }
    ///     }
    /// }
    /// revision = assets.revision();
    /// assert_eq!((store_id, revision), (frame.store_id, frame.revision));
    /// # Ok::<(), boxddd::Error>(())
    /// ```
    pub fn debug_assets(&self) -> DebugAssetStore<'_> {
        DebugAssetStore {
            registry: &self.state().debug_shapes,
        }
    }

    /// Collects a lifecycle-aware, owned debug draw frame.
    ///
    /// Pending persistent-shape events are drained into the frame. Apply them in order before the
    /// commands so renderer caches contain every referenced [`DebugShapeHandle`]. Commands use
    /// world coordinates, while geometry in [`DebugShapeAsset`] remains local to the shape. Box3D
    /// traversal order is not part of this API's contract.
    ///
    /// The frame contains no native borrows and may be retained independently of the world, although
    /// its source [`ShapeId`] values can later become stale. [`DebugShapeHandle`] values remain
    /// scoped to that world's lifetime and must not key a cache shared with another world.
    pub fn debug_draw_frame(&mut self, options: DebugDrawOptions) -> Result<DebugDrawFrame> {
        let mut frame = DebugDrawFrame::default();
        self.debug_draw_frame_into(&mut frame, options)?;
        Ok(frame)
    }

    /// Collects a lifecycle-aware debug draw frame into `out`.
    ///
    /// Only a successful draw advances the frame cursor. A failed draw
    /// leaves the previous frame and all pending changes available for retry.
    pub fn debug_draw_frame_into(
        &mut self,
        out: &mut DebugDrawFrame,
        options: DebugDrawOptions,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;

        {
            // Release the state borrow across the native call.
            let mut commands = std::mem::take(&mut self.state_mut().draw_scratch);
            let mut collector = CollectDebugDraw::new(&mut commands);
            let result = self.debug_draw(&mut collector, options);
            collector.finish();
            if result.is_ok() {
                if out.commands.capacity() > commands.capacity() {
                    out.commands.clear();
                    out.commands.append(&mut commands);
                } else {
                    std::mem::swap(&mut out.commands, &mut commands);
                }
                out.events.clear();
                out.diagnostics.clear();
                self.state().debug_shapes.drain_into(out);
            }
            self.state_mut().draw_scratch = commands;
            result
        }
    }

    /// Runs debug drawing synchronously with a custom sink.
    ///
    /// The sink is borrowed only for this call and receives callbacks in Box3D's unspecified world
    /// traversal order. Positions and transforms are in world coordinates. Safe API calls made
    /// reentrantly by the sink return [`crate::Error::InCallback`]. On unwind-capable targets, the first
    /// sink panic is contained, later callbacks are suppressed, and this method returns
    /// [`crate::Error::CallbackPanicked`]; `panic=abort` targets cannot contain it.
    ///
    /// Use [`World::debug_draw_frame`] for owned persistent-shape lifecycle assets.
    pub fn debug_draw(
        &mut self,
        drawer: &mut impl DebugDraw,
        options: DebugDrawOptions,
    ) -> Result<()> {
        let _call = self.enter_world_call()?;
        with_debug_draw(drawer, options, |draw| {
            unsafe { ffi::b3World_Draw(self.raw(), draw, options.mask_bits) };
            // The registry has its own native callbacks, separate from the sink.
            // Surface their first failure before committing commands or events.
            if let Some(failure) = self.state().debug_shapes.first_failure.get() {
                return Err(failure.into_error());
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Error, Foundation, Sphere};

    #[test]
    fn history_budget_gap_resyncs_all_live_assets() -> Result<()> {
        let f = Foundation::initialize_default()?;
        let mut world = f.create_world(f.world_def())?;
        let body = world.create_body(f.body_def())?;
        let sphere = Sphere::new(Vec3::ZERO, 0.5);
        world.create_sphere_shape(body, &f.shape_def(), &sphere)?;
        world.debug_draw_frame(Default::default())?;
        let revision = world.debug_assets().revision();
        // Simulate a full history without allocating 64 MiB in this test.
        world
            .state()
            .debug_shapes
            .inner
            .borrow_mut()
            .history_geometry_bytes = MAX_HISTORY_GEOMETRY_BYTES;
        world.create_sphere_shape(body, &f.shape_def(), &sphere)?;
        world.debug_draw_frame(Default::default())?;
        let assets = world.debug_assets();
        let mut expected = vec![DebugShapeEvent::ClearAll];
        expected.extend(assets.snapshot().into_iter().map(DebugShapeEvent::Created));
        assert_eq!(expected.len(), 3);
        assert_eq!(assets.changes_since(revision), expected);
        assert!(assets.changes_since(assets.revision()).is_empty());
        Ok(())
    }

    #[test]
    fn low_level_draw_reports_internal_shape_callback_failure() -> Result<()> {
        struct Sink;
        impl DebugDraw for Sink {}

        let f = Foundation::initialize_default()?;
        let mut world = f.create_world(f.world_def())?;
        let body = world.create_body(f.body_def())?;
        world.create_sphere_shape(body, &f.shape_def(), &Sphere::new(Vec3::ZERO, 0.5))?;
        world.state().debug_shapes.panic_next_native_callback();
        assert_eq!(
            world.debug_draw(&mut Sink, Default::default()),
            Err(Error::CallbackPanicked)
        );
        Ok(())
    }

    #[test]
    fn internal_debug_shape_panic_is_contained_and_poisons_the_world() {
        let foundation = Foundation::initialize_default().unwrap();
        let mut world = foundation.create_world(foundation.world_def()).unwrap();
        let body = world.create_body(foundation.body_def()).unwrap();
        world
            .create_sphere_shape(body, &foundation.shape_def(), &Sphere::new(Vec3::ZERO, 0.5))
            .unwrap();

        let mut frame = world.debug_draw_frame(Default::default()).unwrap();
        let previous = frame.clone();
        let shape = world.debug_assets().snapshot()[0].shape_id;
        world.destroy_shape(shape, true).unwrap();
        world
            .create_sphere_shape(
                body,
                &foundation.shape_def(),
                &Sphere::new(Vec3::ZERO, 0.75),
            )
            .unwrap();
        assert!(world.debug_assets().revision() > previous.revision);
        world.state().debug_shapes.panic_next_native_callback();
        assert_eq!(
            world.debug_draw_frame_into(&mut frame, Default::default()),
            Err(Error::CallbackPanicked)
        );
        assert_eq!(frame, previous);
        assert_eq!(
            world.state().debug_shapes.inner.borrow().frame_cursor,
            previous.revision
        );
        assert_eq!(world.gravity().unwrap_err(), Error::OwnerPoisoned);
    }
}
