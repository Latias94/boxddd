use super::{physics_app, physics_world, run_fixed_frames};
use bevy_app::App;
use bevy_boxddd::prelude::*;
use bevy_ecs::entity_disabling::Disabled;
use bevy_ecs::prelude::*;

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
    let foundation = app
        .world()
        .get_non_send::<BoxdddPhysicsContext>()
        .unwrap()
        .foundation()
        .unwrap();
    app.insert_non_send(BoxdddPhysicsContext::new(foundation, &Default::default()).unwrap());
    app.update();
    let (new_b, new_s, new_j) = handles(&app, body, shape, joint);
    assert_ne!(b, new_b);
    assert_ne!(s, new_s);
    assert_ne!(j, new_j);
    app.update();
    assert_eq!(handles(&app, body, shape, joint), (new_b, new_s, new_j));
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
