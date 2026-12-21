//! Safe, ergonomic Rust bindings for Box3D.
//!
//! The crate wraps the primary Box3D simulation APIs with Rust-owned value types, builders,
//! unprefixed `Result`-returning operations, and callback panic containment.
//! Low-level process-global hooks and raw `void*` user data stay outside the ordinary safe API;
//! APIs with an explicit policy live under `boxddd::raw` and are not re-exported by the prelude.
//!
//! # Quick start
//!
//! ```
//! use boxddd::{BodyType, BoxHull, Foundation, Vec3};
//!
//! let foundation = Foundation::initialize_default()?;
//! let mut world = foundation.create_world(
//!     foundation
//!         .world_def_builder()
//!         .gravity(Vec3::new(0.0, -10.0, 0.0))
//!         .build(),
//! )?;
//! let ground = world.create_body(foundation.body_def())?;
//! world.create_hull_shape(
//!     ground,
//!     &foundation.shape_def(),
//!     &BoxHull::new(8.0, 0.5, 8.0)?,
//! )?;
//! let body = world.create_body(
//!     foundation
//!         .body_def_builder()
//!         .body_type(BodyType::Dynamic)
//!         .position([0.0, 4.0, 0.0])
//!         .build(),
//! )?;
//! world.create_hull_shape(
//!     body,
//!     &foundation.shape_def_builder().density(1.0).build(),
//!     &BoxHull::cube(0.5)?,
//! )?;
//! world.step(1.0 / 60.0, 4)?.into_result()?;
//! assert!(world.body(body)?.position()?.y < 4.0);
//! # Ok::<(), boxddd::Error>(())
//! ```
//!
//! Task-focused runnable programs are indexed in the
//! [core example catalog](https://github.com/Latias94/boxddd/blob/main/boxddd/examples/README.md).
//!
//! Access live resources with [`World::body`], [`World::shape`] or [`World::joint`].
//! Their mutable counterparts also expose setters. Definition builders are
//! infallible. The world validates the final values at creation.
//!
//! [`World::step`] uses one worker by default. Set [`WorldDef::worker_count`]
//! above one for the built-in pool, or dispatch scoped batches with
//! [`World::step_with_tasks`]. Both return a [`StepOutcome`] after advancement.

#[doc = "Body definitions, body types, and body builder types."]
pub mod body;
#[doc = "World callback adapters for custom filtering and material mixing."]
pub mod callbacks;
#[doc = "Standalone collision, cast, overlap, distance, manifold, and plane helpers."]
pub mod collision;
mod core {
    pub(crate) mod callback_state;
    pub(crate) mod debug_checks;
    pub(crate) mod ffi_vec;
    pub(crate) mod foundation;
    pub(crate) mod material_mix_registry;
    pub(crate) mod provenance;

    pub(crate) mod units;
    pub(crate) mod validation;
}
#[doc = "Collected debug draw commands and debug draw option types."]
pub mod debug_draw;
#[doc = "Standalone broad-phase dynamic tree wrapper."]
pub mod dynamic_tree;
#[doc = "Error and result types returned by the safe wrapper."]
pub mod error;
#[doc = "Body, contact, joint, and sensor event snapshots read from a world."]
pub mod events;
#[cfg(any(feature = "mint", feature = "glam", feature = "nalgebra"))]
mod interop;
#[doc = "Joint definitions and joint-specific world APIs."]
pub mod joints;
#[doc = "Common imports for applications using `boxddd`."]
pub mod prelude;
#[doc = "World, body, shape, and tree query result types."]
pub mod query;
#[doc = "Explicit raw interop boundary for APIs that expose native Box3D concepts."]
pub mod raw;
#[doc = "Recording and replay support for Box3D simulation traces."]
pub mod recording;
#[doc = "Shape descriptors, native resource owners, and shape data builders."]
pub mod shapes;
#[doc = "Value types for ids, math, contacts, stats, filters, and transforms."]
pub mod types;
#[doc = "World creation, stepping, body APIs, shape APIs, and global metadata."]
pub mod world;

pub use body::{BodyDef, BodyDefBuilder, BodyType};
pub use callbacks::MaterialMixInput;
pub use collision::{
    BoxCastInput, CastOutput, CollisionPlane, DistanceInput, DistanceOutput, LocalManifold,
    PlaneSolverResult, RayCastInput, ShapeCastInput, ShapeCastPairInput, ShapeProxy, Sweep,
    TimeOfImpactInput, TimeOfImpactOutput, TimeOfImpactState, clip_vector,
    collide_capsule_and_sphere, collide_capsules, collide_hull_and_capsule,
    collide_hull_and_sphere, collide_hulls, collide_mesh_and_hull, collide_mesh_and_sphere,
    collide_spheres, collide_triangle_and_capsule, collide_triangle_and_hull,
    collide_triangle_and_sphere, compute_capsule_aabb, compute_capsule_mass, compute_compound_aabb,
    compute_height_field_aabb, compute_hull_aabb, compute_hull_mass, compute_mesh_aabb,
    compute_sphere_aabb, compute_sphere_mass, get_sweep_transform, overlap_capsule,
    overlap_compound, overlap_height_field, overlap_hull, overlap_mesh, overlap_sphere,
    ray_cast_capsule, ray_cast_compound, ray_cast_height_field, ray_cast_hollow_sphere,
    ray_cast_hull, ray_cast_mesh, ray_cast_sphere, shape_cast_capsule, shape_cast_compound,
    shape_cast_height_field, shape_cast_hull, shape_cast_mesh, shape_cast_pair, shape_cast_sphere,
    shape_distance, solve_planes, sweep_transform, time_of_impact,
};
pub use core::foundation::{Foundation, FoundationActivity, FoundationConfig};

pub use debug_draw::{
    DebugAssetSnapshot, DebugAssetStore, DebugCompoundChild, DebugDraw, DebugDrawCommand,
    DebugDrawDiagnostic, DebugDrawFrame, DebugDrawOptions, DebugGeometry, DebugHullFace, DebugMesh,
    DebugMeshTriangle, DebugShapeAsset, DebugShapeEvent, DebugShapeGeometry, DebugShapeHandle,
    HexColor,
};
pub use dynamic_tree::{
    DynamicTree, DynamicTreeBoxCastHit, DynamicTreeCastControl, DynamicTreeClosestHit,
    DynamicTreeClosestResult, DynamicTreeFilter, DynamicTreeHit, DynamicTreeProxy,
    DynamicTreeProxyId, DynamicTreeRayCastHit,
};
pub use error::{Error, Result};
pub use events::{
    BodyMoveEvent, BodyMoveIter, ContactBeginIter, ContactBeginTouch, ContactBeginTouchEvent,
    ContactEndIter, ContactEndTouch, ContactEndTouchEvent, ContactEvents, ContactHit,
    ContactHitEvent, ContactHitIter, JointEvent, JointEventIter, SensorBeginIter, SensorBeginTouch,
    SensorBeginTouchEvent, SensorEndIter, SensorEndTouch, SensorEndTouchEvent, SensorEvents,
};
pub use joints::{
    Axis, DistanceJointDef, FilterJointDef, JointCommon, JointDef, JointTuning, JointType,
    MotionLockJointDef, MotorJointDef, MoverJointDef, ParallelJointDef, PogoJointDef,
    PrismaticJointDef, RevoluteJointDef, SphericalJointDef, TireJointDef, WeldJointDef,
    WheelJointDef,
};
pub use query::{
    BodyCastHit, BodyClosestPoint, MoverPlane, QueryFilter, QueryHit, RayHit, ShapeRayHit,
    TreeStats,
};
pub use recording::{
    RecPlayer, RecPlayerInfo, RecQueryHit, RecQueryInfo, RecQueryType, Recording, RecordingSession,
    ReplayWorldId,
};
pub use shapes::{
    BoxHull, Capsule, Compound, CompoundBuilder, CompoundCapsule, CompoundChild,
    CompoundChildShape, CompoundHull, CompoundMesh, CompoundQueryHit, CompoundSphere,
    HEIGHT_FIELD_HOLE, HeightField, HeightFieldBuilder, Hull, MAX_COMPOUND_MESH_MATERIALS,
    MeshData, MeshDataBuilder, MeshDataOptions, MeshTriangleHit, ScaledBox, ShapeDef,
    ShapeDefBuilder, ShapeHeightField, ShapeHull, ShapeMesh, ShapeType, Sphere, SurfaceMaterial,
};
pub use types::{
    Aabb, BodyId, Capacity, ContactData, ContactId, CosSin, Counters, Filter, JointId, Manifold,
    ManifoldPoint, MassData, Matrix3, Plane, Pos, Profile, Quat, SegmentDistanceResult, ShapeId,
    Transform, Vec2, Vec3, Version, WorldTransform, closest_point_on_segment, compute_cos_sin,
    is_valid_float, line_distance, segment_distance, steiner_inertia,
};
pub use world::{
    BodyMut, BodyRef, BodyToiHit, ExplosionDef, ExplosionDefBuilder, JointMut, JointRef, ShapeMut,
    ShapeRef, StepOutcome, Task, TaskBatch, TaskType, World, WorldDef, WorldDefBuilder,
    allocated_byte_count, is_avx2_available, is_double_precision, version,
};

pub use boxddd_sys::COMPILED_DOUBLE_PRECISION;
const _: () = assert!(cfg!(feature = "double-precision") == boxddd_sys::COMPILED_DOUBLE_PRECISION);
