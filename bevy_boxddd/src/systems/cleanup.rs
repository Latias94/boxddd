//! Capture IDs while components are still readable, even across paused fixed ticks.
use super::*;
use bevy_ecs::prelude::{On, Or, Remove, ResMut, Resource};

#[derive(Resource, Default)]
pub(crate) struct PendingRemovals {
    bodies: Vec<BodyId>,
    shapes: Vec<ShapeId>,
    joints: Vec<JointId>,
}

pub(crate) fn queue_body(
    event: On<Remove<(RigidBody, BoxdddBody)>>,
    handles: Query<&BoxdddBody>,
    mut pending: ResMut<PendingRemovals>,
) {
    if let Ok(body) = handles.get(event.entity) {
        pending.bodies.push(body.id());
    }
}

type ShapeComponents = (BoxdddShape, Collider, PhysicsMaterial, ChildOf, Transform);

pub(crate) fn queue_shape(
    event: On<Remove<ShapeComponents>>,
    handles: Query<&BoxdddShape>,
    mut pending: ResMut<PendingRemovals>,
) {
    if let Ok(shape) = handles.get(event.entity) {
        pending.shapes.push(shape.id());
    }
}

pub(crate) fn queue_joint(
    event: On<Remove<(BoxdddJoint, JointTarget, Joint)>>,
    handles: Query<&BoxdddJoint>,
    mut pending: ResMut<PendingRemovals>,
) {
    if let Ok(joint) = handles.get(event.entity) {
        pending.joints.push(joint.id());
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
    pending.bodies.retain(|&id| {
        let Some(entity) = context.body_entity(id) else {
            return false;
        };
        match context
            .world_mut()
            .expect("registered body")
            .destroy_body(id)
        {
            Ok(()) => {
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
        &'static BoxdddShape,
        &'static Collider,
        Option<&'static PhysicsMaterial>,
        Option<&'static Transform>,
        Option<&'static BoxdddBody>,
        Option<&'static ChildOf>,
    ),
    Or<(
        Changed<Collider>,
        Changed<PhysicsMaterial>,
        Changed<ChildOf>,
        Changed<BoxdddBody>,
        (Without<BoxdddBody>, Changed<Transform>),
    )>,
>;

pub(crate) fn cleanup_removed_colliders(
    mut commands: Commands,
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
    mut pending: ResMut<PendingRemovals>,
    shapes: ChangedShapes,
    bodies: Query<&BoxdddBody>,
) {
    for (shape, collider, material, transform, own_body, parent) in &shapes {
        let descriptor = shape_descriptor(own_body, *collider, material, transform);
        if !resolve_collider_body(own_body, parent, &bodies).is_ok_and(|body| {
            context
                .registry
                .matches_shape(shape.id(), body.id(), descriptor)
        }) {
            pending.shapes.push(shape.id());
        }
    }
    pending.shapes.retain(|&id| {
        let Some(entity) = context.shape_entity(id) else {
            return false;
        };
        match context
            .world_mut()
            .expect("registered shape")
            .destroy_shape(id, true)
        {
            Ok(()) => {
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
    (&'static BoxdddJoint, &'static JointTarget, &'static Joint),
    Or<(Changed<JointTarget>, Changed<Joint>)>,
>;

pub(crate) fn cleanup_removed_joints(
    mut commands: Commands,
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
    mut pending: ResMut<PendingRemovals>,
    joints: ChangedJoints,
    bodies: Query<&BoxdddBody>,
) {
    for (id, target, joint) in &joints {
        if !resolve_joint_bodies(target, &bodies)
            .is_ok_and(|endpoints| context.registry.matches_joint(id.id(), endpoints, *joint))
        {
            pending.joints.push(id.id());
        }
    }
    pending.joints.retain(|&id| {
        let Some(entity) = context.joint_entity(id) else {
            return false;
        };
        match context
            .world_mut()
            .expect("registered joint")
            .destroy_joint(id, true)
        {
            Ok(()) => {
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
