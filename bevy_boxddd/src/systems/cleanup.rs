//! Capture IDs while components are still readable, even across paused fixed ticks.
use super::*;
use bevy_ecs::prelude::{Discard, On, Or, Remove, ResMut, Resource};

#[derive(Resource, Default)]
pub(crate) struct PendingRemovals {
    bodies: Vec<(Entity, BodyId)>,
    shapes: Vec<(Entity, ShapeId)>,
    joints: Vec<(Entity, JointId)>,
}

pub(crate) fn queue_body(
    event: On<Remove<RigidBody>>,
    handles: Query<&BoxdddBody, Allow<Disabled>>,
    mut pending: ResMut<PendingRemovals>,
) {
    if let Ok(body) = handles.get(event.entity) {
        pending.bodies.push((event.entity, body.id()));
    }
}

type ShapeComponents = (Collider, PhysicsMaterial, ChildOf, Transform);

pub(crate) fn queue_shape(
    event: On<Remove<ShapeComponents>>,
    handles: Query<&BoxdddShape, Allow<Disabled>>,
    mut pending: ResMut<PendingRemovals>,
) {
    if let Ok(shape) = handles.get(event.entity) {
        pending.shapes.push((event.entity, shape.id()));
    }
}

pub(crate) fn queue_joint(
    event: On<Remove<(JointTarget, Joint)>>,
    handles: Query<&BoxdddJoint, Allow<Disabled>>,
    mut pending: ResMut<PendingRemovals>,
) {
    if let Ok(joint) = handles.get(event.entity) {
        pending.joints.push((event.entity, joint.id()));
    }
}

// Discard also fires before a replacement. Immutable handle components ensure
// that replacing a handle cannot bypass these observers via a mutable query.
pub(crate) fn discard_body(
    event: On<Discard<BoxdddBody>>,
    handles: Query<&BoxdddBody, Allow<Disabled>>,
    mut pending: ResMut<PendingRemovals>,
) {
    if let Ok(handle) = handles.get(event.entity) {
        pending.bodies.push((event.entity, handle.id()));
    }
}

pub(crate) fn discard_shape(
    event: On<Discard<BoxdddShape>>,
    handles: Query<&BoxdddShape, Allow<Disabled>>,
    mut pending: ResMut<PendingRemovals>,
) {
    if let Ok(handle) = handles.get(event.entity) {
        pending.shapes.push((event.entity, handle.id()));
    }
}

pub(crate) fn discard_joint(
    event: On<Discard<BoxdddJoint>>,
    handles: Query<&BoxdddJoint, Allow<Disabled>>,
    mut pending: ResMut<PendingRemovals>,
) {
    if let Ok(handle) = handles.get(event.entity) {
        pending.joints.push((event.entity, handle.id()));
    }
}

// contains_* checks the native owner's records without making an FFI call.
// Only a definite stale/foreign result should evict an owned handle.
pub(crate) fn reconcile_stale_handles(
    mut commands: Commands,
    mut context: NonSendMut<BoxdddPhysicsContext>,
    bodies: Query<(Entity, &BoxdddBody), Allow<Disabled>>,
    shapes: Query<(Entity, &BoxdddShape), Allow<Disabled>>,
    joints: Query<(Entity, &BoxdddJoint), Allow<Disabled>>,
) {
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
}

// Body destruction also destroys all attached native objects. Retire those
// mappings first so duplicate notifications and shared joints are harmless.
pub(crate) fn cleanup_removed_bodies(
    mut commands: Commands,
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
    mut pending: ResMut<PendingRemovals>,
) {
    pending.bodies.retain(|&(entity, id)| {
        if !context.registry.owns_body(entity, id) {
            return false;
        }
        match context
            .world_mut()
            .expect("registered body")
            .destroy_body(id)
        {
            Ok(())
            | Err(boxddd::Error::StaleHandle { .. } | boxddd::Error::ForeignHandle { .. }) => {
                context.registry.remove_body(id, &mut commands);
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

type ChangedShapes<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static BoxdddShape,
        &'static Collider,
        Option<&'static PhysicsMaterial>,
        Option<&'static Transform>,
        Option<&'static ChildOf>,
    ),
    (
        Allow<Disabled>,
        Or<(
            Changed<Collider>,
            Changed<PhysicsMaterial>,
            Changed<ChildOf>,
            Changed<BoxdddBody>,
            (Without<BoxdddBody>, Changed<Transform>),
        )>,
    ),
>;

pub(crate) fn cleanup_removed_colliders(
    mut commands: Commands,
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
    mut pending: ResMut<PendingRemovals>,
    shapes: ChangedShapes,
) {
    for (entity, shape, collider, material, transform, parent) in &shapes {
        let own_body = context.registry.body_id(entity);
        let descriptor = shape_descriptor(own_body, *collider, material, transform);
        if !resolve_collider_body(own_body, parent, &context.registry)
            .is_ok_and(|body| context.registry.matches_shape(shape.id(), body, descriptor))
        {
            pending.shapes.push((entity, shape.id()));
        }
    }
    pending.shapes.retain(|&(entity, id)| {
        if !context.registry.owns_shape(entity, id) {
            return false;
        }
        match context
            .world_mut()
            .expect("registered shape")
            .destroy_shape(id, true)
        {
            Ok(())
            | Err(boxddd::Error::StaleHandle { .. } | boxddd::Error::ForeignHandle { .. }) => {
                context.registry.remove_shape(id);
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

type ChangedJoints<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static BoxdddJoint,
        &'static JointTarget,
        &'static Joint,
    ),
    (Allow<Disabled>, Or<(Changed<JointTarget>, Changed<Joint>)>),
>;

pub(crate) fn cleanup_removed_joints(
    mut commands: Commands,
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
    mut pending: ResMut<PendingRemovals>,
    joints: ChangedJoints,
) {
    for (entity, id, target, joint) in &joints {
        if !resolve_joint_bodies(target, &context.registry)
            .is_ok_and(|endpoints| context.registry.matches_joint(id.id(), endpoints, *joint))
        {
            pending.joints.push((entity, id.id()));
        }
    }
    pending.joints.retain(|&(entity, id)| {
        if !context.registry.owns_joint(entity, id) {
            return false;
        }
        match context
            .world_mut()
            .expect("registered joint")
            .destroy_joint(id, true)
        {
            Ok(())
            | Err(boxddd::Error::StaleHandle { .. } | boxddd::Error::ForeignHandle { .. }) => {
                context.registry.remove_joint(id);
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
