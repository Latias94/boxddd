//! Bevy resources that own the native physics world and plugin settings.

use crate::components::{
    BodySettings, BoxdddJoint, BoxdddShape, Collider, Joint, PhysicsMaterial, RigidBody,
};
use crate::systems::PendingRemovals;
use bevy_ecs::prelude::{Commands, Entity, Resource};
use bevy_math::{Quat, Vec3};
use boxddd::{BodyId, Foundation, JointId, ShapeId, World};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_CONTEXT_ID: AtomicU64 = AtomicU64::new(1);

/// How the plugin reports recoverable errors from fixed-update systems.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub enum BoxdddErrorPolicy {
    /// Emit [`crate::BoxdddErrorMessage`] only.
    #[default]
    MessageOnly,
    /// Emit [`crate::BoxdddErrorMessage`] and log the error.
    MessageAndLog,
}

/// Runtime settings used by [`crate::BoxdddPhysicsPlugin`].
#[derive(Resource, Clone, Debug)]
pub struct BoxdddPhysicsSettings {
    /// Gravity used when creating the native Box3D world.
    pub gravity: Vec3,
    /// Box3D sub-step count used for each fixed step.
    pub sub_step_count: i32,
    /// Optional Bevy fixed timestep override in seconds.
    pub fixed_timestep_seconds: Option<f64>,
    /// Error reporting policy for plugin systems.
    pub error_policy: BoxdddErrorPolicy,
}

impl Default for BoxdddPhysicsSettings {
    fn default() -> Self {
        Self {
            gravity: Vec3::new(0.0, -10.0, 0.0),
            sub_step_count: 4,
            fixed_timestep_seconds: Some(1.0 / 60.0),
            error_policy: BoxdddErrorPolicy::MessageOnly,
        }
    }
}

#[derive(Debug)]
struct FoundationWorld {
    foundation: &'static Foundation,
    world: World,
}

/// Non-send resource that owns one Foundation-backed native Box3D world and ECS id mappings.
///
/// `boxddd::World` is intentionally `!Send`/`!Sync`; Bevy apps should access
/// this resource from main-thread systems and move plain snapshots across
/// threads when needed.
#[derive(Debug)]
pub struct BoxdddPhysicsContext {
    pub(crate) context_id: u64,
    runtime: Option<FoundationWorld>,
    pub(crate) registry: PhysicsRegistry,
    pub(crate) pending_removals: PendingRemovals,
    pub(crate) needs_shape_resync: bool,
    pub(crate) needs_joint_resync: bool,
    pub(crate) last_step_failed: bool,
    pub(crate) pending_step_error: Option<boxddd::Error>,
}

impl BoxdddPhysicsContext {
    /// Creates a context and native Box3D world from plugin settings.
    pub fn new(
        foundation: &'static Foundation,
        settings: &BoxdddPhysicsSettings,
    ) -> boxddd::Result<Self> {
        let gravity = boxddd::Vec3::new(settings.gravity.x, settings.gravity.y, settings.gravity.z);
        let world =
            foundation.create_world(foundation.world_def_builder().gravity(gravity).build())?;
        Ok(Self::from_runtime(foundation, world))
    }

    /// Creates a context without a native world.
    ///
    /// This is used after startup world creation fails so the app can keep
    /// running while reporting the failure through the configured error policy.
    pub fn disabled() -> Self {
        Self {
            context_id: NEXT_CONTEXT_ID.fetch_add(1, Ordering::Relaxed),
            runtime: None,
            registry: PhysicsRegistry::default(),
            pending_removals: PendingRemovals::default(),
            needs_shape_resync: false,
            needs_joint_resync: false,
            last_step_failed: true,
            pending_step_error: None,
        }
    }

    fn from_runtime(foundation: &'static Foundation, world: World) -> Self {
        Self {
            context_id: NEXT_CONTEXT_ID.fetch_add(1, Ordering::Relaxed),
            runtime: Some(FoundationWorld { foundation, world }),
            registry: PhysicsRegistry::default(),
            pending_removals: PendingRemovals::default(),
            needs_shape_resync: false,
            needs_joint_resync: false,
            last_step_failed: false,
            pending_step_error: None,
        }
    }

    /// Returns the native world, if startup succeeded.
    pub fn world(&self) -> Option<&World> {
        self.runtime.as_ref().map(|runtime| &runtime.world)
    }

    /// Returns the native world mutably, if startup succeeded.
    pub fn world_mut(&mut self) -> Option<&mut World> {
        self.runtime.as_mut().map(|runtime| &mut runtime.world)
    }

    pub(crate) fn world_and_registry_mut(&mut self) -> Option<(&mut World, &mut PhysicsRegistry)> {
        let (world, registry, _) = self.runtime_parts_mut()?;
        Some((world, registry))
    }

    pub(crate) fn runtime_parts_mut(
        &mut self,
    ) -> Option<(&mut World, &mut PhysicsRegistry, &mut PendingRemovals)> {
        Some((
            &mut self.runtime.as_mut()?.world,
            &mut self.registry,
            &mut self.pending_removals,
        ))
    }

    /// Returns the Foundation paired with the native world, if startup succeeded.
    pub fn foundation(&self) -> Option<&'static Foundation> {
        self.runtime.as_ref().map(|runtime| runtime.foundation)
    }

    /// Returns the Bevy entity mapped to a native body id.
    pub fn body_entity(&self, body_id: BodyId) -> Option<Entity> {
        self.registry.bodies.get(&body_id).map(|body| body.entity)
    }

    /// Returns the Bevy entity mapped to a native shape id.
    pub fn shape_entity(&self, shape_id: ShapeId) -> Option<Entity> {
        self.registry
            .shapes
            .get(&shape_id)
            .map(|shape| shape.entity)
    }

    /// Returns the Bevy entity mapped to a native joint id.
    pub fn joint_entity(&self, joint_id: JointId) -> Option<Entity> {
        self.registry
            .joints
            .get(&joint_id)
            .map(|joint| joint.entity)
    }
}

// Handle components are mirrors. Check both directions before retiring an ID,
// and follow adjacency links when a body takes its attachments with it.
#[derive(Debug, Default)]
pub(crate) struct PhysicsRegistry {
    entity_bodies: HashMap<Entity, BodyId>,
    entity_shapes: HashMap<Entity, ShapeId>,
    entity_joints: HashMap<Entity, JointId>,
    bodies: HashMap<BodyId, BodyEntry>,
    pub(crate) pending_body_types: BTreeMap<Entity, (BodyId, RigidBody)>,
    shapes: HashMap<ShapeId, ShapeEntry>,
    joints: HashMap<JointId, JointEntry>,
}

#[derive(Debug)]
pub(crate) struct BodyEntry {
    pub settings: BodySettings,
    pub synced_pose: Option<boxddd::WorldTransform>,
    entity: Entity,
    shapes: HashSet<ShapeId>,
    joints: HashSet<JointId>,
}

#[derive(Debug)]
struct ShapeEntry {
    entity: Entity,
    body: BodyId,
    descriptor: ShapeDescriptor,
}

#[derive(Debug)]
struct JointEntry {
    entity: Entity,
    bodies: [BodyId; 2],
    descriptor: Joint,
}

impl PhysicsRegistry {
    pub fn body_mappings(&self) -> impl Iterator<Item = (Entity, BodyId)> + '_ {
        self.entity_bodies.iter().map(|(&entity, &id)| (entity, id))
    }

    pub fn shape_mappings(&self) -> impl Iterator<Item = (Entity, ShapeId)> + '_ {
        self.entity_shapes.iter().map(|(&entity, &id)| (entity, id))
    }

    pub fn joint_mappings(&self) -> impl Iterator<Item = (Entity, JointId)> + '_ {
        self.entity_joints.iter().map(|(&entity, &id)| (entity, id))
    }

    pub fn body_id(&self, entity: Entity) -> Option<BodyId> {
        self.entity_bodies.get(&entity).copied()
    }

    pub fn shape_id(&self, entity: Entity) -> Option<ShapeId> {
        self.entity_shapes.get(&entity).copied()
    }

    pub fn joint_id(&self, entity: Entity) -> Option<JointId> {
        self.entity_joints.get(&entity).copied()
    }

    pub fn owns_body(&self, entity: Entity, id: BodyId) -> bool {
        self.body_id(entity) == Some(id)
            && self
                .bodies
                .get(&id)
                .is_some_and(|entry| entry.entity == entity)
    }

    pub fn owns_shape(&self, entity: Entity, id: ShapeId) -> bool {
        self.shape_id(entity) == Some(id)
            && self
                .shapes
                .get(&id)
                .is_some_and(|entry| entry.entity == entity)
    }

    pub fn owns_joint(&self, entity: Entity, id: JointId) -> bool {
        self.joint_id(entity) == Some(id)
            && self
                .joints
                .get(&id)
                .is_some_and(|entry| entry.entity == entity)
    }

    pub fn body_mut(&mut self, entity: Entity, id: BodyId) -> Option<&mut BodyEntry> {
        self.bodies
            .get_mut(&id)
            .filter(|entry| entry.entity == entity)
    }

    pub fn invalidate_synced_pose(&mut self, entity: Entity, id: BodyId) {
        if let Some(body) = self.body_mut(entity, id) {
            body.synced_pose = None;
        }
    }

    pub fn insert_body(&mut self, entity: Entity, id: BodyId, settings: BodySettings) {
        self.entity_bodies.insert(entity, id);
        self.bodies.insert(
            id,
            BodyEntry {
                settings,
                synced_pose: None,
                entity,
                shapes: HashSet::new(),
                joints: HashSet::new(),
            },
        );
    }

    pub fn insert_shape(
        &mut self,
        entity: Entity,
        body: BodyId,
        descriptor: ShapeDescriptor,
        id: ShapeId,
    ) {
        self.entity_shapes.insert(entity, id);
        self.bodies
            .get_mut(&body)
            .expect("registered body")
            .shapes
            .insert(id);
        self.shapes.insert(
            id,
            ShapeEntry {
                entity,
                body,
                descriptor,
            },
        );
    }

    pub fn insert_joint(
        &mut self,
        entity: Entity,
        bodies: [BodyId; 2],
        descriptor: Joint,
        id: JointId,
    ) {
        self.entity_joints.insert(entity, id);
        for body in bodies {
            self.bodies
                .get_mut(&body)
                .expect("registered endpoint")
                .joints
                .insert(id);
        }
        self.joints.insert(
            id,
            JointEntry {
                entity,
                bodies,
                descriptor,
            },
        );
    }

    pub fn matches_shape(&self, id: ShapeId, body: BodyId, descriptor: ShapeDescriptor) -> bool {
        self.shapes
            .get(&id)
            .is_some_and(|entry| entry.body == body && entry.descriptor == descriptor)
    }

    pub fn matches_joint(&self, id: JointId, bodies: [BodyId; 2], descriptor: Joint) -> bool {
        self.joints
            .get(&id)
            .is_some_and(|entry| entry.bodies == bodies && entry.descriptor == descriptor)
    }

    pub fn remove_shape(&mut self, id: ShapeId) -> Option<Entity> {
        let shape = self.shapes.remove(&id)?;
        self.entity_shapes.remove(&shape.entity);
        if let Some(body) = self.bodies.get_mut(&shape.body) {
            body.shapes.remove(&id);
        }
        Some(shape.entity)
    }

    pub fn remove_joint(&mut self, id: JointId) -> Option<Entity> {
        let joint = self.joints.remove(&id)?;
        self.entity_joints.remove(&joint.entity);
        for body in joint.bodies {
            if let Some(endpoint) = self.bodies.get_mut(&body) {
                endpoint.joints.remove(&id);
            }
        }
        Some(joint.entity)
    }

    pub fn remove_body(&mut self, id: BodyId, commands: &mut Commands<'_, '_>) {
        let Some(body) = self.bodies.remove(&id) else {
            return;
        };
        self.entity_bodies.remove(&body.entity);
        self.pending_body_types.remove(&body.entity);
        for shape in body.shapes {
            if let Some(entity) = self.remove_shape(shape) {
                commands.entity(entity).try_remove::<BoxdddShape>();
            }
        }
        for joint in body.joints {
            if let Some(entity) = self.remove_joint(joint) {
                commands.entity(entity).try_remove::<BoxdddJoint>();
            }
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct ShapeDescriptor {
    pub collider: Collider,
    pub material: PhysicsMaterial,
    pub local_transform: ShapeLocalTransform,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct ShapeLocalTransform {
    pub translation: Vec3,
    pub rotation: Quat,
}

impl ShapeLocalTransform {
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
    };

    pub fn from_transform(transform: Option<&bevy_transform::components::Transform>) -> Self {
        transform.map_or(Self::IDENTITY, |transform| Self {
            translation: transform.translation,
            rotation: transform.rotation,
        })
    }
}
