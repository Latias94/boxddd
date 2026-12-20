use bevy_app::App;
use bevy_boxddd::prelude::*;
use bevy_ecs::message::Messages;
use bevy_math::Vec3;
use bevy_time::{TimePlugin, TimeUpdateStrategy};
use bevy_transform::components::Transform;

fn physics_app(debug_settings: BoxdddDebugDrawSettings) -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin)
        .insert_resource(TimeUpdateStrategy::FixedTimesteps(1))
        .insert_resource(debug_settings)
        .add_plugins(BoxdddPhysicsPlugin::new(boxddd::FoundationConfig::default()));
    app
}

fn run_fixed_frames(app: &mut App, count: usize) {
    for _ in 0..count {
        app.update();
    }
}

fn dynamic_body(app: &mut App, position: Vec3) -> bevy_ecs::entity::Entity {
    app.world_mut()
        .spawn((
            RigidBody::Dynamic,
            Collider::sphere(0.3),
            Transform::from_translation(position),
        ))
        .id()
}

fn first_shape_handle(debug_frame: &BoxdddDebugDrawFrame) -> Option<boxddd::DebugShapeHandle> {
    debug_frame
        .commands()
        .iter()
        .find_map(|command| match command {
            boxddd::DebugDrawCommand::Shape {
                handle: Some(handle),
                ..
            } => Some(*handle),
            _ => None,
        })
}

#[test]
fn debug_draw_collects_shape_events_commands_and_cache_entries() {
    let options = boxddd::DebugDrawOptions {
        draw_joints: false,
        ..Default::default()
    };
    let mut app = physics_app(BoxdddDebugDrawSettings {
        enabled: true,
        options,
    });

    dynamic_body(&mut app, Vec3::new(0.0, 1.0, 0.0));
    run_fixed_frames(&mut app, 2);

    let debug_frame = app.world().resource::<BoxdddDebugDrawFrame>();
    let handle = first_shape_handle(debug_frame).expect("expected a shape draw command");
    assert!(
        debug_frame.events().iter().any(|event| matches!(
            event,
            boxddd::DebugShapeEvent::Created(asset)
                if asset.handle == handle
                    && matches!(asset.geometry.as_ref(), boxddd::DebugShapeGeometry::Sphere { .. })
        )),
        "expected first frame to emit a sphere asset create event: {:?}",
        debug_frame.frame()
    );
    assert!(
        debug_frame.asset(handle).is_some(),
        "created shape asset should be cached before rendering"
    );
}

#[test]
fn disabling_debug_draw_clears_previous_frame_but_keeps_cached_assets() {
    let mut app = physics_app(BoxdddDebugDrawSettings {
        enabled: true,
        options: boxddd::DebugDrawOptions::default(),
    });

    dynamic_body(&mut app, Vec3::new(0.0, 1.0, 0.0));
    run_fixed_frames(&mut app, 2);
    assert!(
        !app.world()
            .resource::<BoxdddDebugDrawFrame>()
            .commands()
            .is_empty()
    );
    assert!(
        !app.world()
            .resource::<BoxdddDebugDrawFrame>()
            .assets()
            .is_empty()
    );

    app.world_mut()
        .resource_mut::<BoxdddDebugDrawSettings>()
        .enabled = false;
    run_fixed_frames(&mut app, 1);

    assert!(
        app.world()
            .resource::<BoxdddDebugDrawFrame>()
            .commands()
            .is_empty()
    );
    assert!(
        app.world()
            .resource::<BoxdddDebugDrawFrame>()
            .events()
            .is_empty()
    );
    assert!(
        !app.world()
            .resource::<BoxdddDebugDrawFrame>()
            .assets()
            .is_empty(),
        "turning off collection should not pretend shapes were destroyed"
    );
}

#[test]
fn debug_draw_failure_clears_previous_commands() {
    let mut app = physics_app(BoxdddDebugDrawSettings {
        enabled: true,
        options: boxddd::DebugDrawOptions::default(),
    });

    dynamic_body(&mut app, Vec3::new(0.0, 1.0, 0.0));
    run_fixed_frames(&mut app, 2);
    assert!(
        !app.world()
            .resource::<BoxdddDebugDrawFrame>()
            .commands()
            .is_empty()
    );

    app.world_mut()
        .resource_mut::<BoxdddDebugDrawSettings>()
        .options
        .force_scale = f32::NAN;
    run_fixed_frames(&mut app, 1);

    assert!(
        app.world()
            .resource::<BoxdddDebugDrawFrame>()
            .commands()
            .is_empty()
    );
    assert!(
        app.world()
            .resource::<BoxdddDebugDrawFrame>()
            .events()
            .is_empty()
    );

    let messages = app
        .world_mut()
        .resource_mut::<Messages<BoxdddErrorMessage>>()
        .drain()
        .collect::<Vec<_>>();
    assert!(messages.iter().any(|message| {
        message.operation == BoxdddOperation::DebugDraw
            && message.error
                == boxddd::Error::InvalidValue {
                    context: "debug_draw.force_scale",
                    reason: boxddd::error::InvalidValueReason::NonFinite,
                }
    }));
}

#[test]
fn debug_draw_destroy_events_remove_cached_assets() {
    let mut app = physics_app(BoxdddDebugDrawSettings {
        enabled: true,
        options: boxddd::DebugDrawOptions::default(),
    });

    let entity = dynamic_body(&mut app, Vec3::new(0.0, 1.0, 0.0));
    run_fixed_frames(&mut app, 2);
    let handle = first_shape_handle(app.world().resource::<BoxdddDebugDrawFrame>())
        .expect("expected shape handle before despawn");
    assert!(
        app.world()
            .resource::<BoxdddDebugDrawFrame>()
            .asset(handle)
            .is_some()
    );

    app.world_mut().entity_mut(entity).despawn();
    run_fixed_frames(&mut app, 1);

    let debug_frame = app.world().resource::<BoxdddDebugDrawFrame>();
    assert!(
        debug_frame.events().iter().any(|event| matches!(
            event,
            boxddd::DebugShapeEvent::Destroyed { handle: destroyed } if *destroyed == handle
        )),
        "expected destroy event for despawned shape: {:?}",
        debug_frame.frame()
    );
    assert!(
        debug_frame.asset(handle).is_none(),
        "destroy events should remove cached assets before rendering"
    );
    assert!(
        !debug_frame.commands().iter().any(|command| matches!(
            command,
            boxddd::DebugDrawCommand::Shape { handle: Some(active), .. } if *active == handle
        )),
        "current frame should not draw retired handles"
    );
}

#[test]
fn clearing_cached_assets_recovers_every_live_shape_and_shares_geometry() {
    let mut app = physics_app(BoxdddDebugDrawSettings {
        enabled: true,
        ..Default::default()
    });
    dynamic_body(&mut app, Vec3::Y);
    dynamic_body(&mut app, Vec3::X);
    app.world_mut().spawn((
        RigidBody::Static,
        Collider::cube(0.25),
        Transform::from_xyz(3.0, 0.0, 0.0),
    ));
    run_fixed_frames(&mut app, 2);
    let context = app.world().get_non_send::<BoxdddPhysicsContext>().unwrap();
    let assets = context.world().unwrap().debug_assets().snapshot();
    assert_eq!(assets.len(), 3);
    app.world_mut()
        .resource_mut::<BoxdddDebugDrawFrame>()
        .clear_cached_assets();
    assert!(
        app.world()
            .resource::<BoxdddDebugDrawFrame>()
            .assets()
            .is_empty()
    );
    app.update();
    let frame = app.world().resource::<BoxdddDebugDrawFrame>();
    assert_eq!(frame.assets().len(), assets.len());
    assert!(frame.diagnostics().is_empty());
    for asset in assets {
        let cached = frame.asset(asset.handle).unwrap();
        assert_eq!(cached.shape_id, asset.shape_id);
        assert!(std::sync::Arc::ptr_eq(&asset.geometry, &cached.geometry));
    }
}

#[test]
fn debug_draw_collects_joint_commands_when_enabled() {
    let options = boxddd::DebugDrawOptions {
        draw_shapes: false,
        draw_joints: true,
        ..Default::default()
    };
    let mut app = physics_app(BoxdddDebugDrawSettings {
        enabled: true,
        options,
    });

    let body_a = dynamic_body(&mut app, Vec3::new(-0.5, 1.0, 0.0));
    let body_b = dynamic_body(&mut app, Vec3::new(0.5, 1.0, 0.0));
    app.world_mut()
        .spawn((JointTarget::new(body_a, body_b), Joint::distance(1.0)));

    run_fixed_frames(&mut app, 2);

    let commands = app.world().resource::<BoxdddDebugDrawFrame>();
    assert!(!commands.commands().is_empty());
    assert!(
        commands.commands().iter().any(|command| matches!(
            command,
            boxddd::DebugDrawCommand::Segment { .. }
                | boxddd::DebugDrawCommand::Point { .. }
                | boxddd::DebugDrawCommand::Sphere { .. }
        )),
        "expected joint debug drawing to emit visible primitives: {:?}",
        commands.commands()
    );
}

#[test]
fn failed_draw_and_another_reader_cannot_consume_cache_updates() {
    let mut app = physics_app(BoxdddDebugDrawSettings {
        enabled: true,
        ..Default::default()
    });
    let old = dynamic_body(&mut app, Vec3::X);
    run_fixed_frames(&mut app, 2);
    let retired = first_shape_handle(app.world().resource::<BoxdddDebugDrawFrame>()).unwrap();
    app.world_mut()
        .resource_mut::<BoxdddDebugDrawSettings>()
        .options
        .force_scale = f32::NAN;
    app.world_mut().entity_mut(old).despawn();
    let new = dynamic_body(&mut app, Vec3::Y);
    app.update();
    let shape = app.world().get::<BoxdddShape>(new).unwrap().id();
    let revision = {
        let mut context = app
            .world_mut()
            .get_non_send_mut::<BoxdddPhysicsContext>()
            .unwrap();
        let frame = context
            .world_mut()
            .unwrap()
            .debug_draw_frame(Default::default())
            .unwrap();
        assert!(!frame.events.is_empty());
        frame.revision
    };
    app.world_mut()
        .resource_mut::<BoxdddDebugDrawSettings>()
        .options = Default::default();
    app.update();
    let frame = app.world().resource::<BoxdddDebugDrawFrame>();
    assert_eq!(frame.frame().revision, revision);
    assert!(frame.asset(retired).is_none());
    assert_eq!(frame.assets().len(), 1);
    assert_eq!(
        frame
            .asset(first_shape_handle(frame).unwrap())
            .unwrap()
            .shape_id,
        shape
    );
    assert!(frame.diagnostics().is_empty());
}

#[test]
fn replacing_world_reloads_assets_even_when_revision_and_handle_match() {
    let mut app = physics_app(BoxdddDebugDrawSettings {
        enabled: true,
        ..Default::default()
    });
    let original = app
        .world_mut()
        .spawn((RigidBody::Static, Collider::sphere(1.0)))
        .id();
    run_fixed_frames(&mut app, 2);
    let cache = app.world().resource::<BoxdddDebugDrawFrame>();
    let handle = first_shape_handle(cache).unwrap();
    let (store_id, revision) = (cache.frame().store_id, cache.frame().revision);
    assert!(matches!(
        cache.asset(handle).unwrap().geometry.as_ref(),
        boxddd::DebugShapeGeometry::Sphere { radius: 1.0, .. }
    ));

    app.world_mut().despawn(original);
    let foundation = app
        .world()
        .get_non_send::<BoxdddPhysicsContext>()
        .unwrap()
        .foundation()
        .unwrap();
    let replacement = BoxdddPhysicsContext::new(foundation, app.world().resource()).unwrap();
    app.insert_non_send(replacement);
    app.world_mut()
        .spawn((RigidBody::Static, Collider::sphere(2.0)));
    app.update();
    let cache = app.world().resource::<BoxdddDebugDrawFrame>();
    assert_ne!(cache.frame().store_id, store_id);
    assert_eq!(cache.frame().revision, revision);
    assert_eq!(first_shape_handle(cache), Some(handle));
    assert!(matches!(
        cache.asset(handle).unwrap().geometry.as_ref(),
        boxddd::DebugShapeGeometry::Sphere { radius: 2.0, .. }
    ));
}
