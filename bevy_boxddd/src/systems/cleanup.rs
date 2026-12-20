//! Capture IDs while components are still readable, even across paused fixed ticks.
use super::*;
use bevy_ecs::component::ComponentIdFor;
use bevy_ecs::prelude::{DetectChanges, Discard, Local, On, Or, Remove, ResMut, Resource};
use bevy_ecs::query::QueryItem;
use std::collections::HashMap;
use std::hash::Hash;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RemovalReason {
    Forced,
    Rebuild,
}

// Preserve deterministic retry order while keeping dedup and context-restore
// lookups O(1). A discarded handle or removed declaration takes precedence
// over a rebuild, regardless of observer order or a failed previous tick.
#[derive(Debug)]
struct PendingQueue<Id> {
    order: Vec<(Entity, Id)>,
    entries: HashMap<(Entity, Id), RemovalReason>,
}

impl<Id> Default for PendingQueue<Id> {
    fn default() -> Self {
        Self {
            order: Vec::new(),
            entries: HashMap::new(),
        }
    }
}

impl<Id: Copy + Eq + Hash> PendingQueue<Id> {
    fn push(&mut self, entity: Entity, id: Id, reason: RemovalReason) {
        let key = (entity, id);
        if let Some(existing) = self.entries.get_mut(&key) {
            if reason == RemovalReason::Forced {
                *existing = reason;
            }
        } else {
            self.entries.insert(key, reason);
            self.order.push(key);
        }
    }

    fn contains(&self, entity: Entity, id: Id) -> bool {
        self.entries.contains_key(&(entity, id))
    }

    fn has_forced(&self, entity: Entity, id: Id) -> bool {
        self.entries.get(&(entity, id)) == Some(&RemovalReason::Forced)
    }

    fn retain(&mut self, mut keep: impl FnMut(Entity, Id, RemovalReason) -> bool) {
        let entries = &mut self.entries;
        self.order.retain(|&key| {
            let Some(&reason) = entries.get(&key) else {
                return false;
            };
            if keep(key.0, key.1, reason) {
                true
            } else {
                entries.remove(&key);
                false
            }
        });
    }
}

/// Context-independent set of entities whose optional collider components
/// (`PhysicsMaterial`, `ChildOf`, `Transform`) were removed between fixed ticks,
/// including across same-tick in-place `mem::swap` context swaps.
#[derive(Resource, Default)]
pub(crate) struct PendingShapeRebuilds(EntityHashSet);

#[derive(Debug, Default)]
pub(crate) struct PendingRemovals {
    bodies: PendingQueue<BodyId>,
    shapes: PendingQueue<ShapeId>,
    joints: PendingQueue<JointId>,
}

impl PendingRemovals {
    pub(crate) fn has_body(&self, entity: Entity, id: BodyId) -> bool {
        self.bodies.contains(entity, id)
    }

    pub(crate) fn has_forced_shape(&self, entity: Entity, id: ShapeId) -> bool {
        self.shapes.has_forced(entity, id)
    }

    pub(crate) fn has_forced_joint(&self, entity: Entity, id: JointId) -> bool {
        self.joints.has_forced(entity, id)
    }

    fn push_body(&mut self, entity: Entity, id: BodyId) {
        self.bodies.push(entity, id, RemovalReason::Forced);
    }

    fn push_shape(&mut self, entity: Entity, id: ShapeId, reason: RemovalReason) {
        self.shapes.push(entity, id, reason);
    }

    fn push_joint(&mut self, entity: Entity, id: JointId, reason: RemovalReason) {
        self.joints.push(entity, id, reason);
    }
}

pub(crate) fn queue_body(
    event: On<Remove<RigidBody>>,
    context: Option<NonSendMut<BoxdddPhysicsContext>>,
) {
    let Some(mut context) = context else {
        return;
    };
    if let Some(id) = context.registry.body_id(event.entity) {
        context.pending_removals.push_body(event.entity, id);
    }
}

pub(crate) fn queue_shape(
    event: On<Remove<Collider>>,
    context: Option<NonSendMut<BoxdddPhysicsContext>>,
) {
    let Some(mut context) = context else {
        return;
    };
    if let Some(id) = context.registry.shape_id(event.entity) {
        context
            .pending_removals
            .push_shape(event.entity, id, RemovalReason::Forced);
    }
}

pub(crate) fn queue_shape_rebuild(
    event: On<Remove<(PhysicsMaterial, ChildOf, Transform)>>,
    collider_id: ComponentIdFor<Collider>,
    context: Option<NonSendMut<BoxdddPhysicsContext>>,
    mut rebuilds: Option<ResMut<PendingShapeRebuilds>>,
) {
    if !event
        .trigger()
        .new_archetype
        .is_some_and(|archetype| archetype.contains(*collider_id))
    {
        return;
    }
    if let Some(rebuilds) = rebuilds.as_mut() {
        rebuilds.0.insert(event.entity);
    }
    let Some(mut context) = context else {
        return;
    };
    if let Some(id) = context.registry.shape_id(event.entity) {
        context
            .pending_removals
            .push_shape(event.entity, id, RemovalReason::Rebuild);
    }
}

pub(crate) fn queue_joint(
    event: On<Remove<(JointTarget, Joint)>>,
    context: Option<NonSendMut<BoxdddPhysicsContext>>,
) {
    let Some(mut context) = context else {
        return;
    };
    if let Some(id) = context.registry.joint_id(event.entity) {
        context
            .pending_removals
            .push_joint(event.entity, id, RemovalReason::Forced);
    }
}

// Discard also fires before a replacement. Immutable handle components ensure
// that replacing a handle cannot bypass these observers via a mutable query.
pub(crate) fn discard_body(
    event: On<Discard<BoxdddBody>>,
    handles: Query<&BoxdddBody, Allow<Disabled>>,
    context: Option<NonSendMut<BoxdddPhysicsContext>>,
) {
    let Some(mut context) = context else {
        return;
    };
    if let Ok(handle) = handles.get(event.entity)
        && context.registry.owns_body(event.entity, handle.id())
    {
        context
            .pending_removals
            .push_body(event.entity, handle.id());
    }
}

pub(crate) fn discard_shape(
    event: On<Discard<BoxdddShape>>,
    handles: Query<&BoxdddShape, Allow<Disabled>>,
    context: Option<NonSendMut<BoxdddPhysicsContext>>,
) {
    let Some(mut context) = context else {
        return;
    };
    if let Ok(handle) = handles.get(event.entity)
        && context.registry.owns_shape(event.entity, handle.id())
    {
        context
            .pending_removals
            .push_shape(event.entity, handle.id(), RemovalReason::Forced);
    }
}

pub(crate) fn discard_joint(
    event: On<Discard<BoxdddJoint>>,
    handles: Query<&BoxdddJoint, Allow<Disabled>>,
    context: Option<NonSendMut<BoxdddPhysicsContext>>,
) {
    let Some(mut context) = context else {
        return;
    };
    if let Ok(handle) = handles.get(event.entity)
        && context.registry.owns_joint(event.entity, handle.id())
    {
        context
            .pending_removals
            .push_joint(event.entity, handle.id(), RemovalReason::Forced);
    }
}

type Declared<'w, 's, Handle, Filter> =
    Query<'w, 's, Option<&'static Handle>, (Allow<Disabled>, Filter)>;

#[derive(SystemParam)]
pub(crate) struct Declarations<'w, 's> {
    bodies: Declared<'w, 's, BoxdddBody, With<RigidBody>>,
    shapes: Declared<'w, 's, BoxdddShape, With<Collider>>,
    joints: Declared<'w, 's, BoxdddJoint, (With<JointTarget>, With<Joint>)>,
}

// contains_* checks the native owner's records without making an FFI call.
// Only a definite stale/foreign result should evict an owned handle.
pub(crate) fn reconcile_stale_handles(
    mut commands: Commands,
    mut context: NonSendMut<BoxdddPhysicsContext>,
    mut last_context_id: Local<u64>,
    bodies: Query<(Entity, &BoxdddBody), Allow<Disabled>>,
    shapes: Query<(Entity, &BoxdddShape), Allow<Disabled>>,
    joints: Query<(Entity, &BoxdddJoint), Allow<Disabled>>,
    declarations: Declarations,
) {
    // Re-inserting or swapping a context can miss observer removals of optional
    // components while absent; request a one-shot full descriptor resync.
    if context.is_added() || *last_context_id != context.context_id {
        *last_context_id = context.context_id;
        context.needs_shape_resync = true;
        context.needs_joint_resync = true;
    }
    for (entity, handle) in &bodies {
        let id = handle.id();
        if !context.registry.owns_body(entity, id) {
            commands.entity(entity).try_remove::<BoxdddBody>();
        } else if context
            .world()
            .is_some_and(|world| world.contains_body(id) == Ok(false))
        {
            context.registry.remove_body(id, &mut commands);
            commands.entity(entity).try_remove::<BoxdddBody>();
        }
    }
    for (entity, handle) in &shapes {
        let id = handle.id();
        if !context.registry.owns_shape(entity, id) {
            commands.entity(entity).try_remove::<BoxdddShape>();
        } else if context
            .world()
            .is_some_and(|world| world.contains_shape(id) == Ok(false))
        {
            context.registry.remove_shape(id);
            commands.entity(entity).try_remove::<BoxdddShape>();
        }
    }
    for (entity, handle) in &joints {
        let id = handle.id();
        if !context.registry.owns_joint(entity, id) {
            commands.entity(entity).try_remove::<BoxdddJoint>();
        } else if context
            .world()
            .is_some_and(|world| world.contains_joint(id) == Ok(false))
        {
            context.registry.remove_joint(id);
            commands.entity(entity).try_remove::<BoxdddJoint>();
        }
    }

    // A restored context can own objects whose handles disappeared while another
    // context was active. Matching handles already passed the native checks above.
    // Keep forced removals detached through retries. Rebuilds can still be
    // cancelled if the declaration matches the original descriptor again.
    let Some((world, registry, pending)) = context.runtime_parts_mut() else {
        return;
    };
    let mut dead_bodies = Vec::new();
    let mut restored_bodies = Vec::new();
    for (entity, id) in registry.body_mappings() {
        let declaration = declarations.bodies.get(entity);
        if matches!(declaration, Ok(Some(handle)) if handle.id() == id) {
            continue;
        }
        if world.contains_body(id) == Ok(false) {
            dead_bodies.push(id);
        } else if declaration.is_err() {
            pending.push_body(entity, id);
        } else if !pending.has_body(entity, id) {
            restored_bodies.push((entity, id));
        }
    }
    for id in dead_bodies {
        registry.remove_body(id, &mut commands);
    }
    for (entity, id) in restored_bodies {
        registry.invalidate_synced_pose(entity, id);
        commands.entity(entity).insert(BoxdddBody(id));
    }

    let mut dead_shapes = Vec::new();
    for (entity, id) in registry.shape_mappings() {
        let declaration = declarations.shapes.get(entity);
        if matches!(declaration, Ok(Some(handle)) if handle.id() == id) {
            continue;
        }
        if world.contains_shape(id) == Ok(false) {
            dead_shapes.push(id);
        } else if declaration.is_err() {
            pending.push_shape(entity, id, RemovalReason::Forced);
        } else if !pending.has_forced_shape(entity, id) {
            commands.entity(entity).insert(BoxdddShape(id));
        }
    }
    for id in dead_shapes {
        registry.remove_shape(id);
    }

    let mut dead_joints = Vec::new();
    for (entity, id) in registry.joint_mappings() {
        let declaration = declarations.joints.get(entity);
        if matches!(declaration, Ok(Some(handle)) if handle.id() == id) {
            continue;
        }
        if world.contains_joint(id) == Ok(false) {
            dead_joints.push(id);
        } else if declaration.is_err() {
            pending.push_joint(entity, id, RemovalReason::Forced);
        } else if !pending.has_forced_joint(entity, id) {
            commands.entity(entity).insert(BoxdddJoint(id));
        }
    }
    for id in dead_joints {
        registry.remove_joint(id);
    }
}

// Body destruction also destroys all attached native objects. Retire those
// mappings first so duplicate notifications and shared joints are harmless.
pub(crate) fn cleanup_removed_bodies(
    mut commands: Commands,
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
) {
    let Some((world, registry, pending)) = context.runtime_parts_mut() else {
        return;
    };
    pending.bodies.retain(|entity, id, _| {
        if !registry.owns_body(entity, id) {
            return false;
        }
        match world.destroy_body(id) {
            Ok(())
            | Err(boxddd::Error::StaleHandle { .. } | boxddd::Error::ForeignHandle { .. }) => {
                registry.remove_body(id, &mut commands);
                commands.entity(entity).try_remove::<BoxdddBody>();
                false
            }
            Err(error) => {
                report_error(
                    &settings,
                    &mut errors,
                    BoxdddErrorMessage {
                        operation: BoxdddOperation::DestroyBody,
                        entity: Some(entity),
                        error,
                    },
                );
                true
            }
        }
    });
}

type ShapeDeclaration = (
    Has<RigidBody>,
    &'static Collider,
    Option<&'static PhysicsMaterial>,
    Option<&'static Transform>,
    Option<&'static ChildOf>,
);

fn shape_matches(
    registry: &PhysicsRegistry,
    entity: Entity,
    id: ShapeId,
    (has_own_rigid_body, collider, material, transform, parent): QueryItem<
        '_,
        '_,
        ShapeDeclaration,
    >,
) -> bool {
    let own_body = registry.body_id(entity);
    resolve_collider_body(has_own_rigid_body, own_body, parent, registry).is_ok_and(|body| {
        let descriptor = shape_descriptor(own_body, *collider, material, transform);
        registry.matches_shape(id, body, descriptor)
    })
}

type ChangedShapes<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static BoxdddShape, ShapeDeclaration),
    (
        Allow<Disabled>,
        Or<(
            Changed<BoxdddShape>,
            Changed<Collider>,
            Changed<RigidBody>,
            Changed<PhysicsMaterial>,
            Changed<ChildOf>,
            Changed<BoxdddBody>,
            (Without<BoxdddBody>, Changed<Transform>),
        )>,
    ),
>;

#[derive(SystemParam)]
pub(crate) struct ShapeCleanupQueries<'w, 's> {
    changed: ChangedShapes<'w, 's>,
    all: Query<'w, 's, (Entity, &'static BoxdddShape, ShapeDeclaration), Allow<Disabled>>,
    current: Query<'w, 's, ShapeDeclaration, Allow<Disabled>>,
}

pub(crate) fn cleanup_removed_colliders(
    mut commands: Commands,
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
    mut rebuilds: ResMut<PendingShapeRebuilds>,
    queries: ShapeCleanupQueries,
) {
    let resync_all = std::mem::take(&mut context.needs_shape_resync);
    let Some((world, registry, pending)) = context.runtime_parts_mut() else {
        rebuilds.0.clear();
        return;
    };
    for entity in rebuilds.0.drain() {
        if let Some(id) = registry.shape_id(entity)
            && !queries
                .current
                .get(entity)
                .is_ok_and(|declaration| shape_matches(registry, entity, id, declaration))
        {
            pending.push_shape(entity, id, RemovalReason::Rebuild);
        }
    }
    if resync_all {
        for (entity, shape, declaration) in &queries.all {
            if !shape_matches(registry, entity, shape.id(), declaration) {
                pending.push_shape(entity, shape.id(), RemovalReason::Rebuild);
            }
        }
    } else {
        for (entity, shape, declaration) in &queries.changed {
            if !shape_matches(registry, entity, shape.id(), declaration) {
                pending.push_shape(entity, shape.id(), RemovalReason::Rebuild);
            }
        }
    }
    pending.shapes.retain(|entity, id, reason| {
        if !registry.owns_shape(entity, id) {
            return false;
        }
        // Optional component removals and retries can leave the descriptor unchanged.
        if reason == RemovalReason::Rebuild
            && queries
                .current
                .get(entity)
                .is_ok_and(|declaration| shape_matches(registry, entity, id, declaration))
        {
            return false;
        }
        match world.destroy_shape(id, true) {
            Ok(())
            | Err(boxddd::Error::StaleHandle { .. } | boxddd::Error::ForeignHandle { .. }) => {
                registry.remove_shape(id);
                commands.entity(entity).try_remove::<BoxdddShape>();
                false
            }
            Err(error) => {
                report_error(
                    &settings,
                    &mut errors,
                    BoxdddErrorMessage {
                        operation: BoxdddOperation::DestroyShape,
                        entity: Some(entity),
                        error,
                    },
                );
                true
            }
        }
    });
}

type JointDeclaration = (&'static JointTarget, &'static Joint);

fn joint_matches(
    registry: &PhysicsRegistry,
    id: JointId,
    (target, joint): QueryItem<'_, '_, JointDeclaration>,
) -> bool {
    resolve_joint_bodies(target, registry)
        .is_ok_and(|endpoints| registry.matches_joint(id, endpoints, *joint))
}

type ChangedJoints<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static BoxdddJoint, JointDeclaration),
    (
        Allow<Disabled>,
        Or<(Changed<BoxdddJoint>, Changed<JointTarget>, Changed<Joint>)>,
    ),
>;

pub(crate) fn cleanup_removed_joints(
    mut commands: Commands,
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
    joints: ChangedJoints,
    all_joints: Query<(Entity, &BoxdddJoint, JointDeclaration), Allow<Disabled>>,
    current: Query<JointDeclaration, Allow<Disabled>>,
) {
    let resync_all = std::mem::take(&mut context.needs_joint_resync);
    let Some((world, registry, pending)) = context.runtime_parts_mut() else {
        return;
    };
    if resync_all {
        for (entity, joint, declaration) in &all_joints {
            if !joint_matches(registry, joint.id(), declaration) {
                pending.push_joint(entity, joint.id(), RemovalReason::Rebuild);
            }
        }
    } else {
        for (entity, joint, declaration) in &joints {
            if !joint_matches(registry, joint.id(), declaration) {
                pending.push_joint(entity, joint.id(), RemovalReason::Rebuild);
            }
        }
    }
    pending.joints.retain(|entity, id, reason| {
        if !registry.owns_joint(entity, id) {
            return false;
        }
        if reason == RemovalReason::Rebuild
            && current
                .get(entity)
                .is_ok_and(|declaration| joint_matches(registry, id, declaration))
        {
            return false;
        }
        match world.destroy_joint(id, true) {
            Ok(())
            | Err(boxddd::Error::StaleHandle { .. } | boxddd::Error::ForeignHandle { .. }) => {
                registry.remove_joint(id);
                commands.entity(entity).try_remove::<BoxdddJoint>();
                false
            }
            Err(error) => {
                report_error(
                    &settings,
                    &mut errors,
                    BoxdddErrorMessage {
                        operation: BoxdddOperation::DestroyJoint,
                        entity: Some(entity),
                        error,
                    },
                );
                true
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::world::World;

    #[test]
    fn shape_rebuild_queue_ignores_non_colliders_and_despawns() {
        let mut world = World::new();
        world.init_resource::<PendingShapeRebuilds>();
        world.add_observer(queue_shape_rebuild);

        // Non-physics entities losing Transform or despawning must not accumulate.
        let ui = world.spawn(Transform::IDENTITY).id();
        world.entity_mut(ui).remove::<Transform>();
        let vfx = world.spawn(Transform::IDENTITY).id();
        world.despawn(vfx);
        assert!(world.resource::<PendingShapeRebuilds>().0.is_empty());

        // Despawning a collider or removing Collider alongside PhysicsMaterial is a forced removal.
        let despawned = world
            .spawn((Collider::sphere(1.0), Transform::IDENTITY))
            .id();
        world.despawn(despawned);
        let stripped = world
            .spawn((Collider::sphere(1.0), PhysicsMaterial::default()))
            .id();
        world
            .entity_mut(stripped)
            .remove::<(Collider, PhysicsMaterial)>();
        assert!(world.resource::<PendingShapeRebuilds>().0.is_empty());

        // Removing an optional component while Collider remains must be recorded.
        let surviving = world
            .spawn((Collider::sphere(1.0), PhysicsMaterial::default()))
            .id();
        world.entity_mut(surviving).remove::<PhysicsMaterial>();
        assert!(
            world
                .resource::<PendingShapeRebuilds>()
                .0
                .contains(&surviving)
        );
    }
}
