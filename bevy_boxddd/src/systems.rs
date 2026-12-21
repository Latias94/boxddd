//! Fixed-update systems registered by [`crate::BoxdddPhysicsPlugin`].

mod cleanup;
mod mesh;
pub(crate) use cleanup::*;

use crate::components::{
    AngularVelocity, BodySettings, BoxdddBody, BoxdddJoint, BoxdddShape, Collider, ExternalForce,
    ExternalImpulse, Joint, JointTarget, LinearVelocity, PhysicsMaterial, RigidBody,
    TransformSyncMode,
};
use crate::errors::report_error;
use crate::math::{
    to_bevy_transform, to_boxddd_pos, to_boxddd_quat, to_boxddd_vec3, to_boxddd_world_transform,
};
use crate::messages::{
    BoxdddBodyMoveMessage, BoxdddContactBeginMessage, BoxdddContactEndMessage,
    BoxdddContactHitMessage, BoxdddErrorMessage, BoxdddOperation, BoxdddSensorBeginMessage,
    BoxdddSensorEndMessage,
};
use crate::resources::{
    BoxdddPhysicsContext, BoxdddPhysicsSettings, PhysicsRegistry, ShapeDescriptor,
    ShapeLocalTransform,
};
use bevy_ecs::entity::EntityHashSet;
use bevy_ecs::entity_disabling::Disabled;
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::message::{Message, MessageWriter};
use bevy_ecs::prelude::{
    Changed, Commands, Entity, Has, NonSend, NonSendMut, Or, Query, Res, With, Without,
};
use bevy_ecs::query::Allow;
use bevy_ecs::system::SystemParam;
use bevy_math::Vec3;
use bevy_time::{Fixed, Time};
use bevy_transform::components::Transform;
use boxddd::{
    BodyId, BodyType, BoxHull, Capsule as BoxdddCapsule, Compound, DistanceJointDef,
    FilterJointDef, HeightField, Hull, JointId, MotionLockJointDef, MotorJointDef, MoverJointDef,
    ParallelJointDef, PogoJointDef, PrismaticJointDef, RevoluteJointDef, ShapeDef, ShapeId,
    Sphere as BoxdddSphere, SphericalJointDef, TireJointDef, Transform as BoxdddTransform,
    WeldJointDef, WheelJointDef,
};

/// Read local transforms directly, including ancestors without a TransformPlugin.
pub type PoseHierarchy<'w, 's> =
    Query<'w, 's, (Option<&'static Transform>, Option<&'static ChildOf>), Allow<Disabled>>;

/// Query used by [`create_missing_bodies`] for entities awaiting native bodies.
pub type MissingBodyQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static RigidBody,
        Option<&'static BodySettings>,
        Option<&'static Transform>,
        Option<&'static ChildOf>,
        Option<&'static LinearVelocity>,
        Option<&'static AngularVelocity>,
    ),
    Without<BoxdddBody>,
>;

/// Query used by [`create_missing_shapes`] for colliders awaiting native shapes.
pub type MissingShapeQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Has<RigidBody>,
        Option<&'static ChildOf>,
        &'static Collider,
        Option<&'static PhysicsMaterial>,
        Option<&'static Transform>,
    ),
    Without<BoxdddShape>,
>;

/// Query used by [`apply_body_controls`] for runtime body inputs.
pub type BodyControlQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static BoxdddBody,
        Option<&'static RigidBody>,
        Option<&'static LinearVelocity>,
        Option<&'static AngularVelocity>,
        Option<&'static ExternalForce>,
        Option<&'static ExternalImpulse>,
    ),
    Or<(
        With<LinearVelocity>,
        With<AngularVelocity>,
        With<ExternalForce>,
        With<ExternalImpulse>,
    )>,
>;

/// Query used by [`sync_bevy_transforms_to_boxddd`] for Bevy-authored transforms.
pub type BevyToPhysicsBodyQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static BoxdddBody,
        Option<&'static Transform>,
        Option<&'static ChildOf>,
        Option<&'static TransformSyncMode>,
        Option<&'static RigidBody>,
    ),
>;

/// Query used by [`sync_boxddd_transforms_to_bevy`] for physics-authored transforms.
pub type PhysicsToBevyBodyQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static BoxdddBody,
        Option<&'static ChildOf>,
        Option<&'static TransformSyncMode>,
        Option<&'static RigidBody>,
    ),
    With<Transform>,
>;

/// Message writers used to publish one coherent advanced physics step.
#[derive(SystemParam)]
pub struct PhysicsMessageWriters<'w> {
    errors: MessageWriter<'w, BoxdddErrorMessage>,
    body_moves: MessageWriter<'w, BoxdddBodyMoveMessage>,
    contact_begin: MessageWriter<'w, BoxdddContactBeginMessage>,
    contact_end: MessageWriter<'w, BoxdddContactEndMessage>,
    contact_hit: MessageWriter<'w, BoxdddContactHitMessage>,
    sensor_begin: MessageWriter<'w, BoxdddSensorBeginMessage>,
    sensor_end: MessageWriter<'w, BoxdddSensorEndMessage>,
}

/// Creates native Box3D bodies for entities with [`RigidBody`] but no [`BoxdddBody`].
pub fn create_missing_bodies(
    mut commands: Commands,
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
    bodies: MissingBodyQuery,
    hierarchy: PoseHierarchy,
) {
    let Some(foundation) = context.foundation() else {
        return;
    };

    let mut chain = Vec::new();
    for (entity, rigid_body, body_settings, transform, parent, linear_velocity, angular_velocity) in
        &bodies
    {
        // A retryable destruction failure can outlive its ECS handle. Never
        // overwrite the forward mapping while the old object is still owned.
        if context.registry.body_id(entity).is_some() {
            continue;
        }
        let body_settings = body_settings.copied().unwrap_or_default();
        let result = (|| {
            let mut def = foundation.body_def();
            def.body_type = (*rigid_body).into();
            body_settings.apply_to_definition(&mut def)?;
            let pose = authored_pose(
                transform.copied().unwrap_or_default(),
                parent,
                &hierarchy,
                &mut chain,
            )?;
            def.rotation = pose.q;
            def.position = pose.p;
            if let Some(velocity) = linear_velocity {
                def.linear_velocity = to_boxddd_vec3(velocity.0);
            }
            if let Some(velocity) = angular_velocity {
                def.angular_velocity = to_boxddd_vec3(velocity.0);
            }
            context
                .world_mut()
                .expect("live physics context")
                .create_body(def)
        })();

        match result {
            Ok(body_id) => {
                context.registry.insert_body(entity, body_id, body_settings);
                commands.entity(entity).insert(BoxdddBody(body_id));
            }
            Err(error) => report_error(
                &settings,
                &mut errors,
                BoxdddErrorMessage {
                    operation: BoxdddOperation::CreateBody,
                    entity: Some(entity),
                    error,
                },
            ),
        }
    }
}

/// Applies changed runtime body settings to native bodies.
pub fn apply_body_settings(
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
    bodies: Query<(Entity, &BoxdddBody, Option<&BodySettings>), Allow<Disabled>>,
) {
    let Some((world, registry)) = context.world_and_registry_mut() else {
        return;
    };
    for (entity, body, body_settings) in &bodies {
        let Some(entry) = registry.body_mut(entity, body.id()) else {
            continue;
        };
        let requested = body_settings.copied().unwrap_or_default();
        if entry.settings == requested {
            continue;
        }
        let result = world
            .body_mut(body.id())
            .and_then(|body| requested.apply_to_existing_body(body));
        if result.is_ok() {
            entry.settings = requested;
        }
        apply_control_result(&settings, &mut errors, entity, result);
    }
}

/// Body type requests, including changes made while the body is disabled.
pub type ChangedBodyTypes<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static BoxdddBody, &'static RigidBody),
    (
        Or<(Changed<RigidBody>, Changed<BoxdddBody>)>,
        Allow<Disabled>,
    ),
>;

/// Collider declarations that constrain body types even during shape rebuilds.
pub type DeclaredColliders<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Collider,
        Has<RigidBody>,
        Option<&'static ChildOf>,
    ),
    Allow<Disabled>,
>;

/// Updates existing native bodies in place before applying inputs or stepping.
/// Failed requests are retried after collider cleanup on each fixed tick until
/// the requested type changes, the transition succeeds, or the body is removed.
pub fn apply_body_types(
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
    bodies: ChangedBodyTypes,
    colliders: DeclaredColliders,
) {
    let Some((world, registry)) = context.world_and_registry_mut() else {
        return;
    };
    // A newer request supersedes an incompatible one before either is applied.
    for (entity, body, kind) in &bodies {
        if registry.body_id(entity) != Some(body.id()) {
            continue;
        }
        if world.body_type(body.id()).ok() != Some((*kind).into()) {
            registry
                .pending_body_types
                .insert(entity, (body.id(), *kind));
        } else {
            registry.pending_body_types.remove(&entity);
        }
    }
    if registry.pending_body_types.is_empty() {
        return;
    }

    // Cleanup can detach a shape until create_missing_shapes runs later this tick.
    // Use the declared owner even when the native body temporarily has no shapes.
    let mut static_only_bodies = EntityHashSet::default();
    for (entity, collider, has_own_rigid_body, parent) in &colliders {
        if !collider.requires_static_body() {
            continue;
        }
        if has_own_rigid_body {
            static_only_bodies.insert(entity);
        } else if let Some(parent) = parent {
            static_only_bodies.insert(parent.parent());
        }
    }

    let mut pending = std::mem::take(&mut registry.pending_body_types);
    pending.retain(|&entity, &mut (id, kind)| {
        let result = if kind != RigidBody::Static && static_only_bodies.contains(&entity) {
            Err(invalid_combination("body.type"))
        } else {
            world.set_body_type(id, kind.into())
        };
        if result.is_ok() {
            registry.invalidate_synced_pose(entity, id);
            return false;
        }
        apply_control_result(&settings, &mut errors, entity, result);
        true
    });
    registry.pending_body_types = pending;
}

/// Creates native Box3D shapes for entities with [`Collider`] but no [`BoxdddShape`].
///
/// Colliders may live on the body entity itself or on a child entity of a body.
pub fn create_missing_shapes(
    mut commands: Commands,
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
    colliders: MissingShapeQuery,
) {
    let Some(foundation) = context.foundation() else {
        return;
    };

    for (entity, has_own_rigid_body, parent, collider, material, transform) in &colliders {
        if context.registry.shape_id(entity).is_some() {
            continue;
        }
        let own_body = context.registry.body_id(entity);
        let body =
            match resolve_collider_body(has_own_rigid_body, own_body, parent, &context.registry) {
                Ok(body) => body,
                Err(error) => {
                    report_error(
                        &settings,
                        &mut errors,
                        BoxdddErrorMessage {
                            operation: BoxdddOperation::CreateShape,
                            entity: Some(entity),
                            error,
                        },
                    );
                    continue;
                }
            };
        let descriptor = shape_descriptor(own_body, *collider, material, transform);
        let result = collider.validate().and_then(|()| {
            create_shape(
                context.world_mut().expect("live physics context"),
                body,
                descriptor.collider,
                descriptor.local_transform,
                &descriptor.material.shape_def(foundation),
            )
        });

        match result {
            Ok(shape_id) => {
                context
                    .registry
                    .insert_shape(entity, body, descriptor, shape_id);
                commands.entity(entity).insert(BoxdddShape(shape_id));
            }
            Err(error) => report_error(
                &settings,
                &mut errors,
                BoxdddErrorMessage {
                    operation: BoxdddOperation::CreateShape,
                    entity: Some(entity),
                    error,
                },
            ),
        }
    }
}

/// Creates native Box3D joints for entities with [`JointTarget`] and [`Joint`].
pub fn create_missing_joints(
    mut commands: Commands,
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
    joints: Query<(Entity, &JointTarget, &Joint), Without<BoxdddJoint>>,
) {
    if context.world().is_none() {
        return;
    }

    for (entity, target, joint) in &joints {
        if context.registry.joint_id(entity).is_some() {
            continue;
        }
        let result =
            resolve_joint_bodies(target, &context.registry).and_then(|[body_a, body_b]| {
                create_joint(
                    context.world_mut().expect("live physics context"),
                    body_a,
                    body_b,
                    *joint,
                )
                .map(|id| (id, [body_a, body_b]))
            });

        match result {
            Ok((joint_id, endpoints)) => {
                context
                    .registry
                    .insert_joint(entity, endpoints, *joint, joint_id);
                commands.entity(entity).insert(BoxdddJoint(joint_id));
            }
            Err(error) => report_error(
                &settings,
                &mut errors,
                BoxdddErrorMessage {
                    operation: BoxdddOperation::CreateJoint,
                    entity: Some(entity),
                    error,
                },
            ),
        }
    }
}

fn shape_descriptor(
    own_body: Option<BodyId>,
    collider: Collider,
    material: Option<&PhysicsMaterial>,
    transform: Option<&Transform>,
) -> ShapeDescriptor {
    ShapeDescriptor {
        collider,
        material: material.copied().unwrap_or_default(),
        local_transform: if own_body.is_some() {
            ShapeLocalTransform::IDENTITY
        } else {
            ShapeLocalTransform::from_transform(transform)
        },
    }
}

fn resolve_collider_body(
    has_own_rigid_body: bool,
    own_body: Option<BodyId>,
    parent: Option<&ChildOf>,
    registry: &PhysicsRegistry,
) -> boxddd::Result<BodyId> {
    if has_own_rigid_body {
        return own_body.ok_or_else(|| invalid_combination("collider.body"));
    }
    parent
        .and_then(|link| registry.body_id(link.parent()))
        .ok_or_else(|| invalid_combination("collider.parent"))
}

fn resolve_joint_bodies(
    target: &JointTarget,
    registry: &PhysicsRegistry,
) -> boxddd::Result<[BodyId; 2]> {
    let body_a = registry
        .body_id(target.body_a)
        .ok_or_else(|| invalid_combination("joint.target.body_a"))?;
    let body_b = registry
        .body_id(target.body_b)
        .ok_or_else(|| invalid_combination("joint.target.body_b"))?;
    Ok([body_a, body_b])
}

fn step_inputs_ready(world: &boxddd::World, time_step: f32, sub_step_count: i32) -> bool {
    world.check_step_ready(time_step, sub_step_count).is_ok()
}

/// Applies velocity, force, and one-shot impulse components to native bodies.
pub fn apply_body_controls(
    mut commands: Commands,
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
    controls: BodyControlQuery,
    time: Res<Time<Fixed>>,
) {
    let Some((world, registry)) = context.world_and_registry_mut() else {
        return;
    };
    // step_world reports the rejection. Leave all inputs pending for a valid tick.
    if !step_inputs_ready(world, time.delta_secs(), settings.sub_step_count) {
        return;
    }

    for (entity, body, kind, linear_velocity, angular_velocity, force, impulse) in &controls {
        if registry.body_id(entity) != Some(body.id()) {
            continue;
        }
        if let Some(linear_velocity) = linear_velocity {
            apply_control_result(
                &settings,
                &mut errors,
                entity,
                world.set_body_linear_velocity(body.id(), to_boxddd_vec3(linear_velocity.0)),
            );
        }

        if let Some(angular_velocity) = angular_velocity {
            apply_control_result(
                &settings,
                &mut errors,
                entity,
                world.set_body_angular_velocity(body.id(), to_boxddd_vec3(angular_velocity.0)),
            );
        }

        // Box3D ignores forces and impulses on non-dynamic bodies even on success.
        // Also defer when RigidBody switched to Dynamic after Reconcile and the native
        // body has not transitioned yet.
        let awaiting_dynamic =
            registry
                .pending_body_types
                .get(&entity)
                .is_some_and(|&(pending_id, target)| {
                    pending_id == body.id() && target == RigidBody::Dynamic
                })
                || (kind == Some(&RigidBody::Dynamic)
                    && matches!(world.body_type(body.id()), Ok(ty) if ty != BodyType::Dynamic));
        if awaiting_dynamic {
            continue;
        }

        if let Some(force) = force {
            let result = match force.point {
                Some(point) => world.apply_force(
                    body.id(),
                    to_boxddd_vec3(force.force),
                    to_boxddd_pos(point),
                    force.wake,
                ),
                None => {
                    world.apply_force_to_center(body.id(), to_boxddd_vec3(force.force), force.wake)
                }
            };
            apply_control_result(&settings, &mut errors, entity, result);
        }

        if let Some(impulse) = impulse {
            let result = match impulse.point {
                Some(point) => world.apply_linear_impulse(
                    body.id(),
                    to_boxddd_vec3(impulse.impulse),
                    to_boxddd_pos(point),
                    impulse.wake,
                ),
                None => world.apply_linear_impulse_to_center(
                    body.id(),
                    to_boxddd_vec3(impulse.impulse),
                    impulse.wake,
                ),
            };
            if result.is_ok() {
                commands.entity(entity).remove::<ExternalImpulse>();
            }
            apply_control_result(&settings, &mut errors, entity, result);
        }
    }
}

// Walk current locals instead of relying on GlobalTransform propagation in
// PostUpdate. Grouping entities without a Transform contribute the identity.
fn parent_world(
    parent: Option<&ChildOf>,
    hierarchy: &PoseHierarchy,
    chain: &mut Vec<(Entity, Transform)>,
    simulated: impl Fn(Entity) -> boxddd::Result<Option<Transform>>,
) -> boxddd::Result<Transform> {
    chain.clear();
    let mut cursor = parent.map(ChildOf::parent);
    while let Some(entity) = cursor {
        if chain.iter().any(|&(ancestor, _)| ancestor == entity) {
            return Err(invalid_combination("body.parent.cycle"));
        }
        let (transform, next) = hierarchy
            .get(entity)
            .map_err(|_| invalid_combination("body.parent"))?;
        chain.push((entity, transform.copied().unwrap_or_default()));
        cursor = next.map(ChildOf::parent);
    }

    let mut world = Transform::IDENTITY;
    for &(entity, local) in chain.iter().rev() {
        let scale = world.scale * local.scale;
        if !local.scale.is_finite()
            || local.scale.x <= 0.0
            || local.scale != Vec3::splat(local.scale.x)
            || !scale.is_finite()
            || scale.x <= 0.0
        {
            return Err(invalid_combination("body.parent.scale"));
        }
        // A simulated ancestor may still have last tick's local transform.
        world = if let Some(pose) = simulated(entity)? {
            pose.with_scale(scale)
        } else {
            to_boxddd_quat(local.rotation)?;
            world * local
        };
        if !world.translation.is_finite() {
            return Err(invalid_combination("body.parent.translation"));
        }
    }
    Ok(world)
}

fn authored_pose(
    local: Transform,
    parent: Option<&ChildOf>,
    hierarchy: &PoseHierarchy,
    chain: &mut Vec<(Entity, Transform)>,
) -> boxddd::Result<boxddd::WorldTransform> {
    if parent.is_none() {
        return to_boxddd_world_transform(local);
    }
    let parent = parent_world(parent, hierarchy, chain, |_| Ok(None))?;
    to_boxddd_world_transform(parent * local)
}

/// Writes changed Bevy world poses into Box3D for Bevy-authored bodies.
pub fn sync_bevy_transforms_to_boxddd(
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
    bodies: BevyToPhysicsBodyQuery,
    hierarchy: PoseHierarchy,
    time: Res<Time<Fixed>>,
) {
    let Some((world, registry)) = context.world_and_registry_mut() else {
        return;
    };
    if !step_inputs_ready(world, time.delta_secs(), settings.sub_step_count) {
        return;
    }

    let mut chain = Vec::new();
    for (entity, body, transform, parent, sync_mode, rigid_body) in &bodies {
        let mode = effective_sync_mode(world, registry, entity, sync_mode, rigid_body);
        let Some(entry) = registry.body_mut(entity, body.id()) else {
            continue;
        };
        if mode != TransformSyncMode::BevyToPhysics || (transform.is_none() && parent.is_none()) {
            entry.synced_pose = None;
            continue;
        }
        let result = authored_pose(
            transform.copied().unwrap_or_default(),
            parent,
            &hierarchy,
            &mut chain,
        )
        .and_then(|pose| {
            if entry.synced_pose != Some(pose) {
                world.set_body_transform(body.id(), pose.p, pose.q)?;
                entry.synced_pose = Some(pose);
            }
            Ok(())
        });
        if let Err(error) = result {
            entry.synced_pose = None;
            report_error(
                &settings,
                &mut errors,
                BoxdddErrorMessage {
                    operation: BoxdddOperation::SyncTransform,
                    entity: Some(entity),
                    error,
                },
            );
        }
    }
}

/// Advances the Box3D world by Bevy's fixed timestep.
pub fn step_world(
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    time: Res<Time<Fixed>>,
) {
    context.pending_step_error = None;
    let Some(world) = context.world_mut() else {
        return;
    };

    match world.step(time.delta_secs(), settings.sub_step_count) {
        Ok(outcome) => {
            context.last_step_failed = false;
            context.pending_step_error = outcome.into_result().err();
        }
        Err(error) => {
            context.last_step_failed = true;
            context.pending_step_error = Some(error);
        }
    }
}

/// Publishes body, contact, and sensor messages produced by the last advanced step.
pub fn publish_physics_messages(
    context: NonSend<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut messages: PhysicsMessageWriters,
) {
    if context.last_step_failed {
        return;
    }

    let Some(world) = context.world() else {
        return;
    };

    let mut read_error = |error| {
        report_error(
            &settings,
            &mut messages.errors,
            BoxdddErrorMessage {
                operation: BoxdddOperation::ReadEvents,
                entity: None,
                error,
            },
        );
    };
    let body = world.with_body_events_view(|events| {
        publish_events(events, &mut messages.body_moves, &mut read_error, |event| {
            let body_id = event.body_id()?;
            Ok(BoxdddBodyMoveMessage {
                body_id,
                entity: context.body_entity(body_id),
                transform: event.transform(),
                fell_asleep: event.fell_asleep(),
            })
        });
    });
    let contact = world.with_contact_events_view(|begin, end, hit| {
        publish_events(
            begin,
            &mut messages.contact_begin,
            &mut read_error,
            |event| {
                let shape_a = event.shape_a()?;
                let shape_b = event.shape_b()?;
                Ok(BoxdddContactBeginMessage {
                    shape_a,
                    shape_b,
                    entity_a: context.shape_entity(shape_a),
                    entity_b: context.shape_entity(shape_b),
                    contact_id: event.contact_id()?,
                })
            },
        );

        publish_events(end, &mut messages.contact_end, &mut read_error, |event| {
            let shape_a = event.shape_a()?;
            let shape_b = event.shape_b()?;
            Ok(BoxdddContactEndMessage {
                shape_a,
                shape_b,
                entity_a: context.shape_entity(shape_a),
                entity_b: context.shape_entity(shape_b),
                contact_id: event.contact_id()?,
            })
        });

        publish_events(hit, &mut messages.contact_hit, &mut read_error, |event| {
            let shape_a = event.shape_a()?;
            let shape_b = event.shape_b()?;
            Ok(BoxdddContactHitMessage {
                shape_a,
                shape_b,
                entity_a: context.shape_entity(shape_a),
                entity_b: context.shape_entity(shape_b),
                contact_id: event.contact_id()?,
                point: event.point(),
                normal: event.normal(),
                approach_speed: event.approach_speed(),
                user_material_id_a: event.user_material_id_a(),
                user_material_id_b: event.user_material_id_b(),
            })
        });
    });
    let sensor = world.with_sensor_events_view(|begin, end| {
        publish_events(
            begin,
            &mut messages.sensor_begin,
            &mut read_error,
            |event| {
                let sensor_shape = event.sensor_shape()?;
                let visitor_shape = event.visitor_shape()?;
                Ok(BoxdddSensorBeginMessage {
                    sensor_shape,
                    visitor_shape,
                    sensor_entity: context.shape_entity(sensor_shape),
                    visitor_entity: context.shape_entity(visitor_shape),
                })
            },
        );

        publish_events(end, &mut messages.sensor_end, &mut read_error, |event| {
            let sensor_shape = event.sensor_shape()?;
            let visitor_shape = event.visitor_shape()?;
            Ok(BoxdddSensorEndMessage {
                sensor_shape,
                visitor_shape,
                sensor_entity: context.shape_entity(sensor_shape),
                visitor_entity: context.shape_entity(visitor_shape),
            })
        });
    });
    for result in [body, contact, sensor] {
        if let Err(error) = result {
            read_error(error);
        }
    }
}

// Resolve each entry independently. An ambiguous retired handle must not
// discard the rest of the view, including subsequent event kinds.
fn publish_events<E, M: Message>(
    events: impl Iterator<Item = E>,
    writer: &mut MessageWriter<M>,
    read_error: &mut impl FnMut(boxddd::Error),
    resolve: impl Fn(E) -> boxddd::Result<M>,
) {
    for event in events {
        match resolve(event) {
            Ok(message) => {
                writer.write(message);
            }
            Err(error) => read_error(error),
        }
    }
}

fn is_active_physics_body(
    context: &BoxdddPhysicsContext,
    entity: Entity,
    id: BodyId,
    kind: Option<&RigidBody>,
) -> bool {
    kind.is_some()
        && context.registry.owns_body(entity, id)
        && !context.pending_removals.has_body(entity, id)
}

/// Writes Box3D transforms into Bevy for bodies using [`TransformSyncMode::PhysicsToBevy`].
pub fn sync_boxddd_transforms_to_bevy(
    context: NonSend<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
    bodies: PhysicsToBevyBodyQuery,
    mut hierarchy: Query<
        (Option<&'static mut Transform>, Option<&'static ChildOf>),
        Allow<Disabled>,
    >,
) {
    if context.last_step_failed {
        return;
    }
    let Some(world) = context.world() else { return };
    let mut chain = Vec::new();
    let simulated = |entity| {
        let Ok((_, body, _, mode, kind)) = bodies.get(entity) else {
            return Ok(None);
        };
        if !is_active_physics_body(&context, entity, body.id(), kind) {
            return Ok(None);
        }
        if effective_sync_mode(world, &context.registry, entity, mode, kind)
            != TransformSyncMode::PhysicsToBevy
        {
            return Ok(None);
        }
        world
            .body_transform(body.id())
            .map(to_bevy_transform)
            .map(Some)
    };

    for (entity, body, parent, mode, kind) in &bodies {
        if !is_active_physics_body(&context, entity, body.id(), kind) {
            continue;
        }
        if effective_sync_mode(world, &context.registry, entity, mode, kind)
            != TransformSyncMode::PhysicsToBevy
        {
            continue;
        }
        let result = world.body_transform(body.id()).and_then(|pose| {
            let pose = to_bevy_transform(pose);
            if parent.is_none() {
                return Ok((pose.translation, pose.rotation));
            }
            let parent = parent_world(parent, &hierarchy.as_readonly(), &mut chain, simulated)?;
            let inverse = parent.rotation.inverse();
            let translation = (inverse * (pose.translation - parent.translation)) / parent.scale;
            Ok((translation, inverse * pose.rotation))
        });
        match result {
            Ok((translation, rotation)) => {
                if let Ok((Some(mut transform), _)) = hierarchy.get_mut(entity)
                    && (transform.translation != translation || transform.rotation != rotation)
                {
                    transform.translation = translation;
                    transform.rotation = rotation;
                }
            }
            Err(error) => report_error(
                &settings,
                &mut errors,
                BoxdddErrorMessage {
                    operation: BoxdddOperation::SyncTransform,
                    entity: Some(entity),
                    error,
                },
            ),
        }
    }
}

/// Reports the last step error after advanced state has been published and synchronized.
pub fn report_step_error(
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
) {
    let Some(error) = context.pending_step_error.take() else {
        return;
    };
    report_error(
        &settings,
        &mut errors,
        BoxdddErrorMessage {
            operation: BoxdddOperation::StepWorld,
            entity: None,
            error,
        },
    );
}

fn create_shape(
    world: &mut boxddd::World,
    body_id: BodyId,
    collider: Collider,
    local_transform: ShapeLocalTransform,
    shape_def: &ShapeDef,
) -> boxddd::Result<ShapeId> {
    if collider.requires_static_body() && world.body_type(body_id)? != BodyType::Static {
        return Err(invalid_combination("collider.body_type"));
    }

    if local_transform != ShapeLocalTransform::IDENTITY {
        to_boxddd_quat(local_transform.rotation)?;
    }
    match collider {
        Collider::Cuboid { half_extents } => {
            let hull = if local_transform == ShapeLocalTransform::IDENTITY {
                BoxHull::new(half_extents.x, half_extents.y, half_extents.z)?
            } else {
                BoxHull::transformed(
                    half_extents.x,
                    half_extents.y,
                    half_extents.z,
                    to_boxddd_local_transform(local_transform)?,
                )?
            };
            world.create_hull_shape(body_id, shape_def, &hull)
        }
        Collider::Sphere { radius, center } => world.create_sphere_shape(
            body_id,
            shape_def,
            &BoxdddSphere::new(
                to_boxddd_vec3(transform_local_point(local_transform, center)),
                radius,
            ),
        ),
        Collider::Capsule {
            point1,
            point2,
            radius,
        } => {
            let point1 = transform_local_point(local_transform, point1);
            let point2 = transform_local_point(local_transform, point2);
            world.create_capsule_shape(
                body_id,
                shape_def,
                &BoxdddCapsule::new(to_boxddd_vec3(point1), to_boxddd_vec3(point2), radius),
            )
        }
        Collider::MeshBox {
            center,
            extent,
            scale,
            identify_edges,
        } => {
            let (mesh, scale) =
                mesh::box_mesh(center, extent, scale, identify_edges, local_transform)?;
            world.create_mesh_shape(body_id, shape_def, mesh, to_boxddd_vec3(scale))
        }
        Collider::MeshGrid {
            x_count,
            z_count,
            cell_width,
            material_count,
            scale,
            identify_edges,
        } => {
            let (mesh, scale) = mesh::grid_mesh(
                x_count,
                z_count,
                cell_width,
                material_count,
                scale,
                identify_edges,
                local_transform,
            )?;
            let scale = to_boxddd_vec3(scale);
            if material_count > 1 {
                let mut shape_def = shape_def.clone();
                shape_def.materials = vec![shape_def.base_material; material_count as usize];
                return world.create_mesh_shape(body_id, &shape_def, mesh, scale);
            }
            world.create_mesh_shape(body_id, shape_def, mesh, scale)
        }
        Collider::HeightFieldGrid {
            row_count,
            column_count,
            scale,
            make_holes,
        } => {
            if local_transform != ShapeLocalTransform::IDENTITY {
                return Err(invalid_combination(
                    "collider.height_field_grid.local_transform",
                ));
            }
            world.create_height_field_shape(
                body_id,
                shape_def,
                HeightField::grid(row_count, column_count, to_boxddd_vec3(scale), make_holes)?,
            )
        }
        Collider::CompoundSphere {
            center,
            radius,
            material,
        } => world.create_compound_shape(
            body_id,
            shape_def,
            Compound::single_sphere(
                BoxdddSphere::new(
                    to_boxddd_vec3(transform_local_point(local_transform, center)),
                    radius,
                ),
                material,
            )?,
        ),
        Collider::CreatedHull { hull } => world.create_transformed_hull_shape(
            body_id,
            shape_def,
            &create_hull(hull)?,
            to_boxddd_local_transform(local_transform)?,
            boxddd::Vec3::new(1.0, 1.0, 1.0),
        ),
        Collider::TransformedHull {
            hull,
            translation,
            rotation,
            scale,
        } => world.create_transformed_hull_shape(
            body_id,
            shape_def,
            &create_hull(hull)?,
            to_boxddd_local_transform(ShapeLocalTransform {
                translation: transform_local_point(local_transform, translation),
                rotation: local_transform.rotation * rotation,
            })?,
            to_boxddd_vec3(scale),
        ),
    }
}

fn create_hull(hull: crate::components::HullDescriptor) -> boxddd::Result<Hull> {
    match hull {
        crate::components::HullDescriptor::Rock { radius } => Hull::rock(radius),
        crate::components::HullDescriptor::Cylinder {
            height,
            radius,
            y_offset,
            sides,
        } => Hull::cylinder(height, radius, y_offset, sides),
    }
}

fn apply_control_result(
    settings: &BoxdddPhysicsSettings,
    errors: &mut MessageWriter<'_, BoxdddErrorMessage>,
    entity: Entity,
    result: boxddd::Result<()>,
) {
    if let Err(error) = result {
        report_error(
            settings,
            errors,
            BoxdddErrorMessage {
                operation: BoxdddOperation::ApplyBodyControl,
                entity: Some(entity),
                error,
            },
        );
    }
}

fn create_joint(
    world: &mut boxddd::World,
    body_a: BodyId,
    body_b: BodyId,
    joint: Joint,
) -> boxddd::Result<JointId> {
    joint.validate()?;

    match joint {
        Joint::Distance { length } => {
            world.create_joint(DistanceJointDef::new(body_a, body_b).length(length))
        }
        Joint::Revolute => world.create_joint(RevoluteJointDef::new(body_a, body_b)),
        Joint::Spherical => world.create_joint(SphericalJointDef::new(body_a, body_b)),
        Joint::Weld => world.create_joint(WeldJointDef::new(body_a, body_b)),
        Joint::Prismatic => world.create_joint(PrismaticJointDef::new(body_a, body_b)),
        Joint::Wheel => world.create_joint(WheelJointDef::new(body_a, body_b)),
        Joint::Filter => world.create_joint(FilterJointDef::new(body_a, body_b)),
        Joint::Motor => world.create_joint(MotorJointDef::new(body_a, body_b)),
        Joint::Mover => world.create_joint(MoverJointDef::new(body_a, body_b)),
        Joint::Parallel => world.create_joint(ParallelJointDef::new(body_a, body_b)),
        Joint::Pogo => world.create_joint(PogoJointDef::new(body_a, body_b)),
        Joint::Tire => world.create_joint(TireJointDef::new(body_a, body_b)),
        Joint::MotionLock {
            lock_linear_x,
            lock_linear_y,
            lock_linear_z,
            lock_angular_xy,
        } => world.create_joint(MotionLockJointDef {
            lock_linear_x,
            lock_linear_y,
            lock_linear_z,
            lock_angular_xy,
            ..MotionLockJointDef::new(body_a, body_b)
        }),
    }
}

fn effective_sync_mode(
    world: &boxddd::World,
    registry: &PhysicsRegistry,
    entity: Entity,
    mode: Option<&TransformSyncMode>,
    rigid_body: Option<&RigidBody>,
) -> TransformSyncMode {
    if let Some(mode) = mode {
        return *mode;
    }
    let kind = if let Some(&(id, _)) = registry.pending_body_types.get(&entity) {
        // A failed type change was already reported. Leave both transforms
        // untouched if the native body is also unreadable.
        let Ok(kind) = world.body_type(id) else {
            return TransformSyncMode::None;
        };
        kind
    } else {
        rigid_body.copied().unwrap_or_default().into()
    };
    match kind {
        BodyType::Static | BodyType::Kinematic => TransformSyncMode::BevyToPhysics,
        BodyType::Dynamic => TransformSyncMode::PhysicsToBevy,
    }
}

fn to_boxddd_local_transform(value: ShapeLocalTransform) -> boxddd::Result<BoxdddTransform> {
    Ok(BoxdddTransform::new(
        to_boxddd_vec3(value.translation),
        to_boxddd_quat(value.rotation)?,
    ))
}

fn transform_local_point(transform: ShapeLocalTransform, point: Vec3) -> Vec3 {
    transform.translation + transform.rotation * point
}

fn invalid_combination(context: &'static str) -> boxddd::Error {
    boxddd::Error::InvalidValue {
        context,
        reason: boxddd::error::InvalidValueReason::InvalidCombination,
    }
}
