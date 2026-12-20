use super::{physics_app, physics_world, run_fixed_frames};
use bevy_app::App;
use bevy_boxddd::prelude::*;
use bevy_ecs::entity_disabling::Disabled;
use bevy_ecs::prelude::*;
use bevy_math::Vec3;
use bevy_transform::components::Transform;

fn scene() -> (App, Entity, Entity, Entity) {
    let mut app = physics_app(Default::default());
    let anchor = app.world_mut().spawn(RigidBody::Static).id();
    let body = app.world_mut().spawn(RigidBody::Dynamic).id();
    let shape = app
        .world_mut()
        .spawn((ChildOf(body), Collider::sphere(0.5)))
        .id();
    let joint = app
        .world_mut()
        .spawn((JointTarget::new(anchor, body), Joint::Filter))
        .id();
    run_fixed_frames(&mut app, 2);
    (app, body, shape, joint)
}

fn handles(
    app: &App,
    body: Entity,
    shape: Entity,
    joint: Entity,
) -> (BoxdddBody, BoxdddShape, BoxdddJoint) {
    let ecs = app.world();
    let body_handle = *ecs.get::<BoxdddBody>(body).unwrap();
    let shape_handle = *ecs.get::<BoxdddShape>(shape).unwrap();
    let joint_handle = *ecs.get::<BoxdddJoint>(joint).unwrap();
    let context = ecs.get_non_send::<BoxdddPhysicsContext>().unwrap();
    assert_eq!(context.body_entity(body_handle.id()), Some(body));
    assert_eq!(context.shape_entity(shape_handle.id()), Some(shape));
    assert_eq!(context.joint_entity(joint_handle.id()), Some(joint));
    let world = physics_world(app);
    assert_eq!(world.shape_body(shape_handle.id()), Ok(body_handle.id()));
    assert_eq!(world.joint_body_b(joint_handle.id()), Ok(body_handle.id()));
    assert!(ecs.resource::<Messages<BoxdddErrorMessage>>().is_empty());
    (body_handle, shape_handle, joint_handle)
}

fn switch_to_fresh_context(app: &mut App) -> BoxdddPhysicsContext {
    let previous = app
        .world_mut()
        .remove_non_send::<BoxdddPhysicsContext>()
        .unwrap();
    let fresh =
        BoxdddPhysicsContext::new(previous.foundation().unwrap(), &Default::default()).unwrap();
    app.insert_non_send(fresh);
    app.update();
    previous
}

#[test]
fn disabled_despawn_retires_each_native_object_independently() {
    let (mut app, body, shape, joint) = scene();
    let (b, s, j) = handles(&app, body, shape, joint);
    for entity in [shape, joint, body] {
        app.world_mut().entity_mut(entity).insert(Disabled);
    }
    app.world_mut().despawn(shape);
    app.world_mut().despawn(joint);
    app.update();
    assert_eq!(physics_world(&app).contains_shape(s.id()), Ok(false));
    assert_eq!(physics_world(&app).contains_joint(j.id()), Ok(false));
    assert_eq!(physics_world(&app).contains_body(b.id()), Ok(true));
    app.world_mut().despawn(body);
    app.update();
    assert_eq!(physics_world(&app).contains_body(b.id()), Ok(false));
}

#[test]
fn disabled_component_removal_cascades_and_rebuilds_when_enabled() {
    let (mut app, body, shape, joint) = scene();
    let (b, s, j) = handles(&app, body, shape, joint);
    for entity in [body, shape, joint] {
        app.world_mut().entity_mut(entity).insert(Disabled);
    }
    app.world_mut().entity_mut(body).remove::<RigidBody>();
    app.update();
    let world = physics_world(&app);
    assert_eq!(world.contains_body(b.id()), Ok(false));
    assert_eq!(world.contains_shape(s.id()), Ok(false));
    assert_eq!(world.contains_joint(j.id()), Ok(false));
    app.world_mut().entity_mut(body).insert(RigidBody::Dynamic);
    for entity in [body, shape, joint] {
        app.world_mut().entity_mut(entity).remove::<Disabled>();
    }
    app.update();
    handles(&app, body, shape, joint);
}

#[test]
fn disabled_descriptor_edits_retire_attachments_before_reenable() {
    let (mut app, body, shape, joint) = scene();
    let (_, s, j) = handles(&app, body, shape, joint);
    app.world_mut()
        .entity_mut(shape)
        .insert((Disabled, Collider::cube(0.2)));
    app.world_mut()
        .entity_mut(joint)
        .insert((Disabled, Joint::distance(1.0)));
    app.update();
    assert_eq!(physics_world(&app).contains_shape(s.id()), Ok(false));
    assert_eq!(physics_world(&app).contains_joint(j.id()), Ok(false));
    app.world_mut().entity_mut(shape).remove::<Disabled>();
    app.world_mut().entity_mut(joint).remove::<Disabled>();
    app.update();
    handles(&app, body, shape, joint);
}

#[test]
fn copied_handles_never_authorize_destruction_even_on_replacement() {
    let (mut app, body, shape, joint) = scene();
    let original = handles(&app, body, shape, joint);
    let spoof = app.world_mut().spawn(original).id();
    app.world_mut().despawn(spoof);
    let other = app
        .world_mut()
        .spawn((RigidBody::Dynamic, Collider::cube(0.1), Joint::Filter))
        .id();
    app.world_mut()
        .entity_mut(other)
        .insert(JointTarget::new(body, other));
    app.update();
    let old_body = app.world().get::<BoxdddBody>(other).unwrap().id();
    let old_shape = app.world().get::<BoxdddShape>(other).unwrap().id();
    let old_joint = app.world().get::<BoxdddJoint>(other).unwrap().id();
    app.world_mut().entity_mut(other).insert(original);
    app.update();
    let world = physics_world(&app);
    assert_eq!(world.contains_body(old_body), Ok(false));
    assert_eq!(world.contains_shape(old_shape), Ok(false));
    assert_eq!(world.contains_joint(old_joint), Ok(false));
    assert_ne!(original.0, *app.world().get::<BoxdddBody>(other).unwrap());
    app.world_mut().despawn(other);
    app.update();
    assert_eq!(original, handles(&app, body, shape, joint));
}

#[test]
fn replacing_context_rebuilds_the_full_graph_in_one_tick() {
    let (mut app, body, shape, joint) = scene();
    let (b, s, j) = handles(&app, body, shape, joint);
    switch_to_fresh_context(&mut app);
    let (new_b, new_s, new_j) = handles(&app, body, shape, joint);
    assert_ne!(b, new_b);
    assert_ne!(s, new_s);
    assert_ne!(j, new_j);
    app.update();
    assert_eq!(handles(&app, body, shape, joint), (new_b, new_s, new_j));
}

#[test]
fn collider_removal_before_a_context_swap_survives_identical_reinsertion() {
    let (mut app, body, shape, joint) = scene();
    let (b, s, j) = handles(&app, body, shape, joint);
    app.world_mut()
        .entity_mut(shape)
        .remove::<Collider>()
        .insert(Collider::sphere(0.5));
    let context_a = switch_to_fresh_context(&mut app);
    app.insert_non_send(context_a);
    app.update();

    let (same_b, new_s, same_j) = handles(&app, body, shape, joint);
    assert_eq!((same_b, same_j), (b, j));
    assert_ne!(new_s, s);
    assert_eq!(physics_world(&app).contains_shape(s.id()), Ok(false));
}

#[test]
fn collider_removal_immediately_after_restoring_context_still_rebuilds() {
    let (mut app, body, shape, joint) = scene();
    let (b, s, j) = handles(&app, body, shape, joint);
    let context_a = switch_to_fresh_context(&mut app);
    app.insert_non_send(context_a);
    // The entity still carries context B's handle until context A reconciles.
    app.world_mut()
        .entity_mut(shape)
        .remove::<Collider>()
        .insert(Collider::sphere(0.5));
    app.update();

    let (same_b, new_s, same_j) = handles(&app, body, shape, joint);
    assert_eq!((same_b, same_j), (b, j));
    assert_ne!(new_s, s);
    assert_eq!(physics_world(&app).contains_shape(s.id()), Ok(false));
}

fn assert_joint_removal_survives_swap<C: Component + Copy>() {
    let (mut app, body, shape, joint) = scene();
    let (b, s, j) = handles(&app, body, shape, joint);
    let declaration = *app.world().get::<C>(joint).unwrap();
    app.world_mut()
        .entity_mut(joint)
        .remove::<C>()
        .insert(declaration);
    let context_a = switch_to_fresh_context(&mut app);
    app.insert_non_send(context_a);
    app.update();

    let (same_b, same_s, new_j) = handles(&app, body, shape, joint);
    assert_eq!((same_b, same_s), (b, s));
    assert_ne!(new_j, j);
    assert_eq!(physics_world(&app).contains_joint(j.id()), Ok(false));
}

#[test]
fn joint_removal_before_a_context_swap_survives_identical_reinsertion() {
    assert_joint_removal_survives_swap::<Joint>();
}

#[test]
fn joint_target_removal_before_a_context_swap_survives_identical_reinsertion() {
    assert_joint_removal_survives_swap::<JointTarget>();
}

#[test]
fn body_removal_before_a_context_swap_survives_identical_reinsertion() {
    let (mut app, body, shape, joint) = scene();
    let (b, s, j) = handles(&app, body, shape, joint);
    app.world_mut()
        .entity_mut(body)
        .remove::<RigidBody>()
        .insert(RigidBody::Dynamic);
    let context_a = switch_to_fresh_context(&mut app);
    app.insert_non_send(context_a);
    app.update();

    let (new_b, new_s, new_j) = handles(&app, body, shape, joint);
    assert_ne!(new_b, b);
    assert_ne!(new_s, s);
    assert_ne!(new_j, j);
    let world = physics_world(&app);
    assert_eq!(world.contains_body(b.id()), Ok(false));
    assert_eq!(world.contains_shape(s.id()), Ok(false));
    assert_eq!(world.contains_joint(j.id()), Ok(false));
}

#[test]
fn observers_ignore_declaration_and_handle_removals_while_context_is_absent() {
    let (mut app, body, shape, joint) = scene();
    let original = handles(&app, body, shape, joint);
    let ecs = app.world_mut();
    let context = ecs.remove_non_send::<BoxdddPhysicsContext>().unwrap();
    ecs.entity_mut(body)
        .remove::<RigidBody>()
        .insert(RigidBody::Dynamic)
        .remove::<BoxdddBody>();
    ecs.entity_mut(shape)
        .insert(PhysicsMaterial::default())
        .remove::<PhysicsMaterial>()
        .remove::<Collider>()
        .insert(Collider::sphere(0.5))
        .remove::<BoxdddShape>();
    ecs.entity_mut(joint)
        .remove::<Joint>()
        .insert(Joint::Filter)
        .remove::<BoxdddJoint>();
    app.insert_non_send(context);
    app.update();
    assert_eq!(handles(&app, body, shape, joint), original);
}

#[test]
fn restoring_context_rebuilds_collider_when_optional_material_was_removed_offline() {
    let mut app = physics_app(Default::default());
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Dynamic,
            Collider::sphere(0.5),
            PhysicsMaterial {
                friction: 0.9,
                ..Default::default()
            },
        ))
        .id();
    run_fixed_frames(&mut app, 2);
    let original = app.world().get::<BoxdddShape>(entity).unwrap().id();
    assert_eq!(physics_world(&app).shape_friction(original), Ok(0.9));

    let context = app
        .world_mut()
        .remove_non_send::<BoxdddPhysicsContext>()
        .unwrap();
    app.world_mut()
        .entity_mut(entity)
        .remove::<PhysicsMaterial>();
    app.insert_non_send(context);
    app.update();

    let rebuilt = app.world().get::<BoxdddShape>(entity).unwrap().id();
    assert_ne!(rebuilt, original);
    assert_eq!(physics_world(&app).contains_shape(original), Ok(false));
    assert_eq!(
        physics_world(&app).shape_friction(rebuilt),
        Ok(PhysicsMaterial::default().friction)
    );
}

#[test]
fn in_place_context_swap_round_trip_still_rebuilds_removed_material() {
    let mut app = physics_app(Default::default());
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Dynamic,
            Collider::sphere(0.5),
            PhysicsMaterial {
                friction: 0.9,
                ..Default::default()
            },
        ))
        .id();
    run_fixed_frames(&mut app, 2);
    let original = app.world().get::<BoxdddShape>(entity).unwrap().id();

    let foundation = app
        .world()
        .get_non_send::<BoxdddPhysicsContext>()
        .unwrap()
        .foundation()
        .unwrap();
    let settings = app.world().resource::<BoxdddPhysicsSettings>().clone();
    let mut other = BoxdddPhysicsContext::new(foundation, &settings).unwrap();
    std::mem::swap(
        &mut *app.world_mut().non_send_mut::<BoxdddPhysicsContext>(),
        &mut other,
    );
    app.world_mut()
        .entity_mut(entity)
        .remove::<PhysicsMaterial>();
    std::mem::swap(
        &mut *app.world_mut().non_send_mut::<BoxdddPhysicsContext>(),
        &mut other,
    );
    app.update();

    let rebuilt = app.world().get::<BoxdddShape>(entity).unwrap().id();
    assert_ne!(rebuilt, original);
    assert_eq!(physics_world(&app).contains_shape(original), Ok(false));
    assert_eq!(
        physics_world(&app).shape_friction(rebuilt),
        Ok(PhysicsMaterial::default().friction)
    );
}

#[test]
fn foreign_body_handle_inserted_after_reconcile_does_not_overwrite_unrelated_transform() {
    use bevy_app::FixedUpdate;
    use bevy_ecs::schedule::IntoScheduleConfigs;

    #[derive(Resource, Copy, Clone)]
    struct CopyBodyHandle {
        src: Entity,
        dst: Entity,
    }

    fn copy_handle_after_reconcile(
        mut commands: Commands,
        pair: Option<Res<CopyBodyHandle>>,
        bodies: Query<&BoxdddBody>,
    ) {
        if let Some(pair) = pair
            && let Ok(&handle) = bodies.get(pair.src)
        {
            commands.entity(pair.dst).insert(handle);
        }
    }

    let mut app = physics_app(Default::default());
    app.add_systems(
        FixedUpdate,
        copy_handle_after_reconcile
            .after(BoxdddPhysicsSet::Reconcile)
            .before(BoxdddPhysicsSet::Transforms),
    );
    let real_body = app
        .world_mut()
        .spawn((
            RigidBody::Dynamic,
            Collider::sphere(0.5),
            Transform::from_xyz(0.0, 10.0, 0.0),
        ))
        .id();
    let unrelated = app
        .world_mut()
        .spawn(Transform::from_xyz(42.0, 42.0, 42.0))
        .id();
    app.insert_resource(CopyBodyHandle {
        src: real_body,
        dst: unrelated,
    });
    run_fixed_frames(&mut app, 3);
    assert_eq!(
        app.world().get::<Transform>(unrelated).unwrap().translation,
        Vec3::new(42.0, 42.0, 42.0)
    );
}

#[test]
fn restoring_context_reconnects_survivors_and_retires_offline_despawns() {
    let (mut app, body, shape, joint) = scene();
    let doomed = app
        .world_mut()
        .spawn((RigidBody::Dynamic, Collider::cube(0.2), Joint::Filter))
        .id();
    app.world_mut()
        .entity_mut(doomed)
        .insert(JointTarget::new(body, doomed));
    app.update();
    let original = handles(&app, body, shape, joint);
    let (b, s, j) = handles(&app, doomed, doomed, doomed);
    let before = physics_world(&app).body_position(original.0.id()).unwrap();
    let context_a = switch_to_fresh_context(&mut app);
    let replacement = handles(&app, body, shape, joint);
    assert_ne!(replacement.0, original.0);
    assert_ne!(replacement.1, original.1);
    assert_ne!(replacement.2, original.2);
    app.world_mut().despawn(doomed);
    app.world_mut().entity_mut(shape).insert(Disabled);
    app.world_mut().entity_mut(joint).insert(Disabled);
    app.update();

    app.insert_non_send(context_a);
    app.update();
    assert_eq!(handles(&app, body, shape, joint), original);
    let world = physics_world(&app);
    assert!(world.body_position(original.0.id()).unwrap().y < before.y);
    assert_eq!(world.contains_body(b.id()), Ok(false));
    assert_eq!(world.contains_shape(s.id()), Ok(false));
    assert_eq!(world.contains_joint(j.id()), Ok(false));
    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    assert_eq!(context.body_entity(b.id()), None);
    assert_eq!(context.shape_entity(s.id()), None);
    assert_eq!(context.joint_entity(j.id()), None);
    app.update();
    assert_eq!(handles(&app, body, shape, joint), original);
}

#[test]
fn restoring_context_retires_removed_declarations_and_resyncs_kinematic_pose() {
    let (mut app, body, shape, joint) = scene();
    app.world_mut().entity_mut(body).insert((
        RigidBody::Kinematic,
        Transform::IDENTITY,
        LinearVelocity(Vec3::X),
    ));
    run_fixed_frames(&mut app, 3);
    let (b, s, j) = handles(&app, body, shape, joint);
    assert!(physics_world(&app).body_position(b.id()).unwrap().x > 0.0);

    let context_a = switch_to_fresh_context(&mut app);
    app.world_mut().entity_mut(shape).remove::<Collider>();
    app.world_mut().entity_mut(joint).remove::<JointTarget>();
    app.world_mut()
        .entity_mut(body)
        .insert(LinearVelocity(Vec3::ZERO));
    app.update();
    app.insert_non_send(context_a);
    app.update();
    let world = physics_world(&app);
    assert_eq!(app.world().get::<BoxdddBody>(body), Some(&b));
    assert_eq!(
        world.body_position(b.id()).unwrap(),
        boxddd::Pos::new(0.0, 0.0, 0.0)
    );
    assert_eq!(world.contains_shape(s.id()), Ok(false));
    assert_eq!(world.contains_joint(j.id()), Ok(false));
    assert!(app.world().get::<BoxdddShape>(shape).is_none());
    assert!(app.world().get::<BoxdddJoint>(joint).is_none());
}

#[test]
fn restoring_context_recreates_native_objects_destroyed_while_offline() {
    let (mut app, body, shape, joint) = scene();
    let (b, s, j) = handles(&app, body, shape, joint);
    let mut context_a = switch_to_fresh_context(&mut app);
    let world = context_a.world_mut().unwrap();
    world.destroy_shape(s.id(), true).unwrap();
    world.destroy_joint(j.id(), true).unwrap();
    app.insert_non_send(context_a);
    app.update();
    let (same_b, next_s, next_j) = handles(&app, body, shape, joint);
    assert_eq!(same_b, b);
    assert_ne!(next_s, s);
    assert_ne!(next_j, j);

    let mut context_a = switch_to_fresh_context(&mut app);
    context_a.world_mut().unwrap().destroy_body(b.id()).unwrap();
    app.insert_non_send(context_a);
    app.update();
    let rebuilt = handles(&app, body, shape, joint);
    assert_ne!(rebuilt.0, b);
    assert_ne!(rebuilt.1, next_s);
    assert_ne!(rebuilt.2, next_j);
}

#[test]
fn failed_child_body_never_attaches_its_collider_to_the_parent() {
    let mut app = physics_app(Default::default());
    let parent = app
        .world_mut()
        .spawn((
            RigidBody::Static,
            Transform::from_scale(Vec3::new(2.0, 1.0, 1.0)),
        ))
        .id();
    let child = app
        .world_mut()
        .spawn((
            ChildOf(parent),
            RigidBody::Dynamic,
            Collider::cuboid(0.5, 0.5, 0.5),
            Transform::IDENTITY,
        ))
        .id();
    run_fixed_frames(&mut app, 2);
    let id = app.world().get::<BoxdddBody>(parent).unwrap().id();
    assert!(app.world().get::<BoxdddBody>(child).is_none());
    assert!(physics_world(&app).body_shapes(id).unwrap().is_empty());
    assert!(app.world().get::<BoxdddShape>(child).is_none());

    // A previously attached collider must also detach when the child requests its own body.
    app.world_mut().entity_mut(child).remove::<RigidBody>();
    app.update();
    assert_eq!(physics_world(&app).body_shapes(id).unwrap().len(), 1);
    app.world_mut().entity_mut(child).insert(RigidBody::Dynamic);
    app.update();
    assert!(physics_world(&app).body_shapes(id).unwrap().is_empty());
    assert!(app.world().get::<BoxdddShape>(child).is_none());
}

fn sibling_spheres() -> (App, boxddd::ShapeId, Entity, boxddd::ShapeId) {
    let mut app = physics_app(Default::default());
    let body = app.world_mut().spawn(RigidBody::Dynamic).id();
    let [sibling, shape] = std::array::from_fn(|_| {
        app.world_mut()
            .spawn((ChildOf(body), Collider::sphere(1.0)))
            .id()
    });
    run_fixed_frames(&mut app, 2);
    let sibling_id = app.world().get::<BoxdddShape>(sibling).unwrap().id();
    let shape_id = app.world().get::<BoxdddShape>(shape).unwrap().id();
    (app, sibling_id, shape, shape_id)
}

fn set_density(app: &mut App, shape: boxddd::ShapeId, density: f32) {
    app.world_mut()
        .non_send_mut::<BoxdddPhysicsContext>()
        .world_mut()
        .unwrap()
        .set_shape_density(shape, density, false)
        .unwrap();
}

fn drain_destroy_shape_errors(app: &mut App, entity: Entity) -> usize {
    app.world_mut()
        .resource_mut::<Messages<BoxdddErrorMessage>>()
        .drain()
        .filter(|message| {
            message.operation == BoxdddOperation::DestroyShape && message.entity == Some(entity)
        })
        .count()
}

#[test]
fn failed_shape_removal_retries_once_per_tick_until_mass_recovers() {
    let (mut app, remaining_id, removed, removed_id) = sibling_spheres();
    set_density(&mut app, remaining_id, f32::MAX);
    app.world_mut().entity_mut(removed).remove::<Collider>();
    for tick in 1..=5 {
        app.update();
        assert_eq!(physics_world(&app).contains_shape(removed_id), Ok(true));
        let failures = drain_destroy_shape_errors(&mut app, removed);
        assert_eq!(failures, 1, "unexpected removal attempts on tick {tick}");
    }

    set_density(&mut app, remaining_id, 1.0);
    for _ in 0..3 {
        app.update();
        assert_eq!(physics_world(&app).contains_shape(removed_id), Ok(false));
        assert_eq!(physics_world(&app).contains_shape(remaining_id), Ok(true));
        assert!(app.world().get::<BoxdddShape>(removed).is_none());
        assert!(
            app.world()
                .resource::<Messages<BoxdddErrorMessage>>()
                .is_empty()
        );
    }
}

#[test]
fn failed_shape_removal_retries_after_identical_reinsertion_and_context_swap() {
    let (mut app, sibling, shape, old) = sibling_spheres();
    let body = physics_world(&app).shape_body(old).unwrap();
    set_density(&mut app, sibling, f32::MAX);
    app.world_mut().entity_mut(shape).remove::<Collider>();
    app.update();
    assert_eq!(drain_destroy_shape_errors(&mut app, shape), 1);
    assert_eq!(physics_world(&app).contains_shape(old), Ok(true));

    app.world_mut()
        .entity_mut(shape)
        .insert(Collider::sphere(1.0));
    let context_a = switch_to_fresh_context(&mut app);
    assert_ne!(app.world().get::<BoxdddShape>(shape).unwrap().id(), old);
    assert_eq!(drain_destroy_shape_errors(&mut app, shape), 0);
    app.insert_non_send(context_a);
    app.update();
    assert_eq!(drain_destroy_shape_errors(&mut app, shape), 1);
    assert!(app.world().get::<BoxdddShape>(shape).is_none());
    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    assert_eq!(context.shape_entity(old), Some(shape));
    let world = physics_world(&app);
    assert_eq!(world.contains_shape(old), Ok(true));
    assert_eq!(world.body_shapes(body).unwrap().len(), 2);

    set_density(&mut app, sibling, 1.0);
    app.update();
    assert_eq!(drain_destroy_shape_errors(&mut app, shape), 0);
    let new = app.world().get::<BoxdddShape>(shape).unwrap().id();
    assert_ne!(new, old);
    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    assert_eq!(context.shape_entity(old), None);
    assert_eq!(context.shape_entity(new), Some(shape));
    let world = physics_world(&app);
    assert_eq!(world.contains_shape(old), Ok(false));
    assert_eq!(world.shape_body(new), Ok(body));
    assert_eq!(world.body_shapes(body).unwrap().len(), 2);
}

#[test]
fn reverting_collider_cancels_failed_rebuild_before_mass_recovers() {
    let (mut app, sibling_id, shape, original) = sibling_spheres();
    set_density(&mut app, sibling_id, f32::MAX);
    app.world_mut()
        .entity_mut(shape)
        .insert(Collider::sphere(2.0));
    app.update();
    assert_eq!(drain_destroy_shape_errors(&mut app, shape), 1);
    assert_eq!(physics_world(&app).contains_shape(original), Ok(true));

    app.world_mut()
        .entity_mut(shape)
        .insert(Collider::sphere(1.0));
    for _ in 0..2 {
        app.update();
        assert_eq!(drain_destroy_shape_errors(&mut app, shape), 0);
    }
    set_density(&mut app, sibling_id, 1.0);
    app.update();
    assert_eq!(
        app.world().get::<BoxdddShape>(shape).unwrap().id(),
        original
    );
    assert_eq!(physics_world(&app).contains_shape(original), Ok(true));
}

#[test]
fn removing_body_transform_preserves_its_shape_and_custom_mass() {
    let mut app = physics_app(Default::default());
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Dynamic,
            Collider::sphere(0.5),
            Transform::from_xyz(1.0, 2.0, 3.0),
        ))
        .id();
    run_fixed_frames(&mut app, 2);
    let body = app.world().get::<BoxdddBody>(entity).unwrap().id();
    let original = app.world().get::<BoxdddShape>(entity).unwrap().id();
    let mut custom_mass = physics_world(&app).body_mass_data(body).unwrap();
    custom_mass.mass = 42.0;
    app.world_mut()
        .non_send_mut::<BoxdddPhysicsContext>()
        .world_mut()
        .unwrap()
        .set_body_mass_data(body, custom_mass)
        .unwrap();

    app.world_mut().entity_mut(entity).remove::<Transform>();
    run_fixed_frames(&mut app, 2);
    assert_eq!(
        app.world().get::<BoxdddShape>(entity).unwrap().id(),
        original
    );
    assert_eq!(physics_world(&app).body_mass(body), Ok(custom_mass.mass));
}

#[test]
fn removing_child_transform_rebuilds_sphere_at_body_origin() {
    let mut app = physics_app(Default::default());
    let body = app.world_mut().spawn(RigidBody::Dynamic).id();
    let child = app
        .world_mut()
        .spawn((
            ChildOf(body),
            Collider::sphere(0.5),
            Transform::from_xyz(1.0, 2.0, 3.0),
        ))
        .id();
    run_fixed_frames(&mut app, 2);
    let original = app.world().get::<BoxdddShape>(child).unwrap().id();
    assert_eq!(
        physics_world(&app).shape_sphere(original),
        Ok(boxddd::Sphere::new(boxddd::Vec3::new(1.0, 2.0, 3.0), 0.5))
    );

    app.world_mut().entity_mut(child).remove::<Transform>();
    run_fixed_frames(&mut app, 2);
    let rebuilt = app.world().get::<BoxdddShape>(child).unwrap().id();
    assert_ne!(rebuilt, original);
    assert_eq!(physics_world(&app).contains_shape(original), Ok(false));
    assert_eq!(
        physics_world(&app).shape_sphere(rebuilt),
        Ok(boxddd::Sphere::new(boxddd::Vec3::ZERO, 0.5))
    );
}

#[test]
fn collider_removal_overrides_a_no_op_material_removal() {
    let (mut app, body, shape, joint) = scene();
    let original = handles(&app, body, shape, joint);
    app.world_mut()
        .entity_mut(shape)
        .insert(PhysicsMaterial::default());
    app.update();
    app.world_mut()
        .entity_mut(shape)
        .remove::<PhysicsMaterial>();
    app.update();
    assert_eq!(handles(&app, body, shape, joint), original);

    app.world_mut()
        .entity_mut(shape)
        .insert(PhysicsMaterial::default())
        .remove::<PhysicsMaterial>()
        .remove::<Collider>()
        .insert(Collider::sphere(0.5));
    app.update();
    assert_ne!(handles(&app, body, shape, joint).1, original.1);
    assert_eq!(
        physics_world(&app).contains_shape(original.1.id()),
        Ok(false)
    );
}

#[test]
fn direct_destruction_reconciles_attachments_cascades_and_pending_removals() {
    let (mut app, body, shape, joint) = scene();
    let (b, s, j) = handles(&app, body, shape, joint);
    {
        let mut context = app
            .world_mut()
            .get_non_send_mut::<BoxdddPhysicsContext>()
            .unwrap();
        let world = context.world_mut().unwrap();
        world.destroy_shape(s.id(), true).unwrap();
        world.destroy_joint(j.id(), true).unwrap();
    }
    app.update();
    let (same_b, next_s, next_j) = handles(&app, body, shape, joint);
    assert_eq!(same_b, b);
    assert_ne!(next_s, s);
    assert_ne!(next_j, j);
    app.world_mut()
        .get_non_send_mut::<BoxdddPhysicsContext>()
        .unwrap()
        .world_mut()
        .unwrap()
        .destroy_body(b.id())
        .unwrap();
    app.update();
    let rebuilt = handles(&app, body, shape, joint);
    assert_ne!(rebuilt.0, b);
    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    assert_eq!(context.body_entity(b.id()), None);
    assert_eq!(context.shape_entity(next_s.id()), None);
    assert_eq!(context.joint_entity(next_j.id()), None);
    app.world_mut()
        .get_non_send_mut::<BoxdddPhysicsContext>()
        .unwrap()
        .world_mut()
        .unwrap()
        .destroy_body(rebuilt.0.id())
        .unwrap();
    app.world_mut().despawn(joint);
    app.world_mut().despawn(body);
    run_fixed_frames(&mut app, 3);
    assert!(
        app.world()
            .resource::<Messages<BoxdddErrorMessage>>()
            .is_empty()
    );
    assert_eq!(
        app.world()
            .get_non_send::<BoxdddPhysicsContext>()
            .unwrap()
            .body_entity(rebuilt.0.id()),
        None
    );
}

#[test]
fn clone_resolves_deep_endpoints_in_later_branches_before_creating_handles() {
    let mut app = physics_app(Default::default());
    let ecs = app.world_mut();
    let root = ecs.spawn_empty().id();
    let [a, b, c] = std::array::from_fn(|_| ecs.spawn(ChildOf(root)).id());
    let link = ecs.spawn(ChildOf(a)).id();
    let [first, second] = [b, c].map(|branch| {
        let deep = ecs.spawn(ChildOf(branch)).id();
        ecs.spawn((ChildOf(deep), RigidBody::Dynamic, Collider::cube(0.2)))
            .id()
    });
    ecs.entity_mut(link)
        .insert((JointTarget::new(first, second), Joint::Filter));
    run_fixed_frames(&mut app, 2);
    let copy = clone_physics_hierarchy(app.world_mut(), root).unwrap();
    let ecs = app.world();
    let child = |entity, index: usize| ecs.get::<Children>(entity).unwrap()[index];
    let cloned_link = child(child(copy, 0), 0);
    let [left, right] = [1, 2].map(|index| child(child(child(copy, index), 0), 0));
    assert_ne!(first, left);
    assert_ne!(second, right);
    assert_eq!(
        ecs.get::<JointTarget>(cloned_link),
        Some(&JointTarget::new(left, right))
    );
    assert!(ecs.get::<BoxdddJoint>(cloned_link).is_none());
    for body in [left, right] {
        assert!(ecs.get::<BoxdddBody>(body).is_none());
        assert!(ecs.get::<BoxdddShape>(body).is_none());
    }
    app.update();
    let ecs = app.world();
    let world = physics_world(&app);
    let id = ecs.get::<BoxdddJoint>(cloned_link).unwrap().id();
    assert_eq!(
        world.joint_body_a(id).unwrap(),
        ecs.get::<BoxdddBody>(left).unwrap().id()
    );
    assert_eq!(
        world.joint_body_b(id).unwrap(),
        ecs.get::<BoxdddBody>(right).unwrap().id()
    );
    app.world_mut().despawn(copy);
    app.update();
    assert!(clone_physics_hierarchy(app.world_mut(), copy).is_none());
    handles(&app, second, second, link);
}

#[test]
fn removing_rigid_body_between_reconcile_and_transforms_does_not_overwrite_pose() {
    #[derive(Resource)]
    struct Target(Entity, bool);

    let mut app = physics_app(Default::default());
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Dynamic,
            Collider::sphere(0.5),
            Transform::from_xyz(0.0, 5.0, 0.0),
        ))
        .id();
    run_fixed_frames(&mut app, 2);

    let desired = Vec3::new(12.0, 34.0, 56.0);
    app.insert_resource(Target(entity, true));
    app.add_systems(
        bevy::app::FixedUpdate,
        (move |mut commands: Commands, mut target: ResMut<Target>| {
            if std::mem::take(&mut target.1) {
                commands
                    .entity(target.0)
                    .remove::<RigidBody>()
                    .insert(Transform::from_translation(desired));
            }
        })
        .after(BoxdddPhysicsSet::Reconcile)
        .before(BoxdddPhysicsSet::Transforms),
    );
    app.update();
    assert_eq!(
        app.world().get::<Transform>(entity).unwrap().translation,
        desired
    );
    // Next tick cleans up the native body and handle without clobbering the pose.
    app.update();
    assert!(app.world().get::<BoxdddBody>(entity).is_none());
    assert_eq!(
        app.world().get::<Transform>(entity).unwrap().translation,
        desired
    );
}

#[test]
fn switching_static_to_dynamic_between_reconcile_and_inputs_preserves_impulse() {
    #[derive(Resource)]
    struct Switch(Entity, bool);

    let mut app = physics_app(BoxdddPhysicsSettings {
        gravity: Vec3::ZERO,
        ..Default::default()
    });
    let entity = app
        .world_mut()
        .spawn((
            RigidBody::Static,
            Collider::sphere(0.5),
            Transform::IDENTITY,
        ))
        .id();
    run_fixed_frames(&mut app, 2);

    app.insert_resource(Switch(entity, true));
    app.add_systems(
        bevy::app::FixedUpdate,
        (|mut commands: Commands, mut switch: ResMut<Switch>| {
            if std::mem::take(&mut switch.1) {
                commands.entity(switch.0).insert((
                    RigidBody::Dynamic,
                    ExternalImpulse::at_center(Vec3::new(10.0, 0.0, 0.0)),
                ));
            }
        })
        .after(BoxdddPhysicsSet::Reconcile)
        .before(BoxdddPhysicsSet::Inputs),
    );
    // Tick 1: body is still native Static during Inputs, so the impulse must remain pending.
    app.update();
    assert!(app.world().get::<ExternalImpulse>(entity).is_some());
    // Tick 2: Reconcile transitions the native body to Dynamic, then Inputs consumes the impulse.
    app.update();
    assert!(app.world().get::<ExternalImpulse>(entity).is_none());
    let body_id = app.world().get::<BoxdddBody>(entity).unwrap().id();
    let velocity = physics_world(&app).body_linear_velocity(body_id).unwrap();
    assert!(
        velocity.x > 1.0,
        "expected impulse velocity, got {velocity:?}"
    );
}
