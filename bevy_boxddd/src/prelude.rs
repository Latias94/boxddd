//! Common imports for Bevy applications using `bevy_boxddd`.

pub use crate::{
    AngularVelocity, BodySettings, BoxdddBody, BoxdddBodyMoveMessage, BoxdddContactBeginMessage,
    BoxdddContactEndMessage, BoxdddContactHitMessage, BoxdddDebugDrawFrame,
    BoxdddDebugDrawSettings, BoxdddErrorMessage, BoxdddJoint, BoxdddOperation,
    BoxdddPhysicsContext, BoxdddPhysicsPlugin, BoxdddPhysicsSet, BoxdddPhysicsSettings,
    BoxdddSensorBeginMessage, BoxdddSensorEndMessage, BoxdddShape, Collider, ExternalForce,
    ExternalImpulse, HullDescriptor, Joint, JointTarget, LinearVelocity, PhysicsMaterial,
    PhysicsQueryHit, PhysicsRayHit, RigidBody, TransformSyncMode, boxddd, cast_ray,
    cast_ray_closest, clone_physics_hierarchy, overlap_aabb,
};
pub use boxddd::FoundationConfig;

#[cfg(feature = "debug-gizmos")]
pub use crate::debug_draw::draw_debug_gizmos;
