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
use crate::math::{apply_boxddd_transform, to_boxddd_pos, to_boxddd_quat, to_boxddd_vec3};
use crate::messages::{
    BoxdddBodyMoveMessage, BoxdddContactBeginMessage, BoxdddContactEndMessage,
    BoxdddContactHitMessage, BoxdddErrorMessage, BoxdddOperation, BoxdddSensorBeginMessage,
    BoxdddSensorEndMessage,
};
use crate::resources::{
    BoxdddPhysicsContext, BoxdddPhysicsSettings, PhysicsRegistry, ShapeDescriptor,
    ShapeLocalTransform,
};
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::message::{Message, MessageWriter};
use bevy_ecs::prelude::{
    Changed, Commands, DetectChanges, Entity, NonSend, NonSendMut, Or, Query, Ref, Res, With,
    Without,
};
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

/// Query used by [`create_missing_bodies`] for entities awaiting native bodies.
pub type MissingBodyQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static RigidBody,
        Option<&'static BodySettings>,
        Option<&'static Transform>,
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
        Option<&'static BoxdddBody>,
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
        &'static Transform,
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
        &'static mut Transform,
        Option<&'static TransformSyncMode>,
        Option<&'static RigidBody>,
    ),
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
) {
    let Some(foundation) = context.foundation() else {
        return;
    };

    for (entity, rigid_body, body_settings, transform, linear_velocity, angular_velocity) in &bodies
    {
        let result = (|| {
            let mut def = foundation.body_def();
            def.body_type = (*rigid_body).into();
            body_settings
                .copied()
                .unwrap_or_default()
                .apply_to_definition(&mut def)?;
            if let Some(transform) = transform {
                def.rotation = to_boxddd_quat(transform.rotation)?;
                def.position = to_boxddd_pos(transform.translation);
            }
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
                context.registry.insert_body(entity, body_id);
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
    bodies: Query<(Entity, &BoxdddBody, &BodySettings), Changed<BodySettings>>,
) {
    let Some(world) = context.world_mut() else {
        return;
    };
    for (entity, body, body_settings) in &bodies {
        let result = world
            .body_mut(body.id())
            .and_then(|body| body_settings.apply_to_existing_body(body));
        apply_control_result(&settings, &mut errors, entity, result);
    }
}

/// Updates existing native bodies in place before applying inputs or stepping.
/// Failed requests are retried after collider cleanup on each fixed tick until
/// the requested type changes, the transition succeeds, or the body is removed.
pub fn apply_body_types(
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
    bodies: Query<(Entity, Ref<BoxdddBody>, &RigidBody), Changed<RigidBody>>,
) {
    let Some((world, registry)) = context.world_and_registry_mut() else {
        return;
    };
    // A newer request supersedes an incompatible one before either is applied.
    for (entity, body, kind) in &bodies {
        if !body.is_added() {
            registry
                .pending_body_types
                .insert(entity, (body.id(), *kind));
        }
    }
    registry
        .pending_body_types
        .retain(|&entity, &mut (id, kind)| {
            let result = world.set_body_type(id, kind.into());
            let retry = result.is_err();
            apply_control_result(&settings, &mut errors, entity, result);
            retry
        });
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
    bodies: Query<&BoxdddBody>,
) {
    let Some(foundation) = context.foundation() else {
        return;
    };

    for (entity, own_body, parent, collider, material, transform) in &colliders {
        let body = match resolve_collider_body(own_body, parent, &bodies) {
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
                body.0,
                descriptor.collider,
                descriptor.local_transform,
                &descriptor.material.shape_def(foundation),
            )
        });

        match result {
            Ok(shape_id) => {
                context
                    .registry
                    .insert_shape(entity, body.id(), descriptor, shape_id);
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
    bodies: Query<&BoxdddBody>,
) {
    if context.world().is_none() {
        return;
    }

    for (entity, target, joint) in &joints {
        let result = resolve_joint_bodies(target, &bodies).and_then(|[body_a, body_b]| {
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
    own_body: Option<&BoxdddBody>,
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

fn resolve_collider_body<'a>(
    own_body: Option<&'a BoxdddBody>,
    parent: Option<&ChildOf>,
    bodies: &'a Query<'_, '_, &BoxdddBody>,
) -> boxddd::Result<&'a BoxdddBody> {
    if let Some(body) = own_body {
        return Ok(body);
    }

    let parent = parent
        .map(ChildOf::parent)
        .ok_or_else(|| invalid_combination("collider.parent"))?;
    let body = bodies
        .get(parent)
        .map_err(|_| invalid_combination("collider.parent"))?;
    Ok(body)
}

fn resolve_joint_bodies(
    target: &JointTarget,
    bodies: &Query<'_, '_, &BoxdddBody>,
) -> boxddd::Result<[BodyId; 2]> {
    let body_a = bodies
        .get(target.body_a)
        .map_err(|_| invalid_combination("joint.target.body_a"))?
        .0;
    let body_b = bodies
        .get(target.body_b)
        .map_err(|_| invalid_combination("joint.target.body_b"))?
        .0;
    Ok([body_a, body_b])
}

/// Applies velocity, force, and one-shot impulse components to native bodies.
pub fn apply_body_controls(
    mut commands: Commands,
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
    controls: BodyControlQuery,
) {
    let Some(world) = context.world_mut() else {
        return;
    };

    for (entity, body, linear_velocity, angular_velocity, force, impulse) in &controls {
        if let Some(linear_velocity) = linear_velocity {
            apply_control_result(
                &settings,
                &mut errors,
                entity,
                world.set_body_linear_velocity(body.0, to_boxddd_vec3(linear_velocity.0)),
            );
        }

        if let Some(angular_velocity) = angular_velocity {
            apply_control_result(
                &settings,
                &mut errors,
                entity,
                world.set_body_angular_velocity(body.0, to_boxddd_vec3(angular_velocity.0)),
            );
        }

        if let Some(force) = force {
            let result = match force.point {
                Some(point) => world.apply_force(
                    body.0,
                    to_boxddd_vec3(force.force),
                    to_boxddd_pos(point),
                    force.wake,
                ),
                None => {
                    world.apply_force_to_center(body.0, to_boxddd_vec3(force.force), force.wake)
                }
            };
            apply_control_result(&settings, &mut errors, entity, result);
        }

        if let Some(impulse) = impulse {
            let result = match impulse.point {
                Some(point) => world.apply_linear_impulse(
                    body.0,
                    to_boxddd_vec3(impulse.impulse),
                    to_boxddd_pos(point),
                    impulse.wake,
                ),
                None => world.apply_linear_impulse_to_center(
                    body.0,
                    to_boxddd_vec3(impulse.impulse),
                    impulse.wake,
                ),
            };
            apply_control_result(&settings, &mut errors, entity, result);
            commands.entity(entity).remove::<ExternalImpulse>();
        }
    }
}

/// Writes Bevy transforms into Box3D for bodies using [`TransformSyncMode::BevyToPhysics`].
pub fn sync_bevy_transforms_to_boxddd(
    mut context: NonSendMut<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
    bodies: BevyToPhysicsBodyQuery,
) {
    let Some((world, registry)) = context.world_and_registry_mut() else {
        return;
    };

    for (entity, body, transform, sync_mode, rigid_body) in &bodies {
        if effective_sync_mode(world, registry, entity, sync_mode, rigid_body)
            != TransformSyncMode::BevyToPhysics
        {
            continue;
        }

        let result = to_boxddd_quat(transform.rotation).and_then(|rotation| {
            world.set_body_transform(body.0, to_boxddd_pos(transform.translation), rotation)
        });

        if let Err(error) = result {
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

/// Writes Box3D transforms into Bevy for bodies using [`TransformSyncMode::PhysicsToBevy`].
pub fn sync_boxddd_transforms_to_bevy(
    context: NonSend<BoxdddPhysicsContext>,
    settings: Res<BoxdddPhysicsSettings>,
    mut errors: MessageWriter<BoxdddErrorMessage>,
    mut bodies: PhysicsToBevyBodyQuery,
) {
    if context.last_step_failed {
        return;
    }
    let Some(world) = context.world() else { return };

    for (entity, body, mut transform, sync_mode, rigid_body) in &mut bodies {
        if effective_sync_mode(world, &context.registry, entity, sync_mode, rigid_body)
            != TransformSyncMode::PhysicsToBevy
        {
            continue;
        }

        let result = world.body_transform(body.id());

        match result {
            Ok(boxddd_transform) => apply_boxddd_transform(&mut transform, boxddd_transform),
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
            world.create_mesh_shape(body_id, shape_def, mesh, to_boxddd_vec3(scale))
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
