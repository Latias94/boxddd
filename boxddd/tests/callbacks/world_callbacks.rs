use boxddd::{BodyType, BoxHull, Error, Quat, Sphere, Vec3, World};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

fn foundation() -> &'static boxddd::Foundation {
    boxddd::Foundation::initialize_default().unwrap()
}

struct DropProbe(Arc<AtomicUsize>);

impl Drop for DropProbe {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

fn contact_world() -> (World, boxddd::ShapeId, boxddd::ShapeId) {
    let foundation = foundation();
    let mut world = foundation
        .create_world(
            foundation
                .world_def_builder()
                .gravity(Vec3::new(0.0, -10.0, 0.0))
                .build(),
        )
        .unwrap();
    let ground = world
        .create_body(
            foundation
                .body_def_builder()
                .position([0.0, -0.5, 0.0])
                .build(),
        )
        .unwrap();
    let ground_shape = world
        .create_hull_shape(
            ground,
            &foundation
                .shape_def_builder()
                .enable_custom_filtering(true)
                .build(),
            &BoxHull::new(10.0, 0.5, 10.0).unwrap(),
        )
        .unwrap();
    let sphere = world
        .create_body(
            foundation
                .body_def_builder()
                .body_type(BodyType::Dynamic)
                .position([0.0, 2.0, 0.0])
                .build(),
        )
        .unwrap();
    let sphere_shape = world
        .create_sphere_shape(
            sphere,
            &foundation
                .shape_def_builder()
                .density(1.0)
                .enable_contact_events(true)
                .enable_pre_solve_events(true)
                .enable_custom_filtering(true)
                .build(),
            &Sphere::new([0.0, 0.0, 0.0], 0.5),
        )
        .unwrap();
    (world, ground_shape, sphere_shape)
}

#[test]
fn custom_filter_can_disable_contacts() {
    let (mut world, ground_shape, sphere_shape) = contact_world();
    let calls = Arc::new(AtomicUsize::new(0));
    let saw_expected_pair = Arc::new(AtomicBool::new(false));

    world
        .set_custom_filter({
            let calls = Arc::clone(&calls);
            let saw_expected_pair = Arc::clone(&saw_expected_pair);
            move |a, b| {
                calls.fetch_add(1, Ordering::Relaxed);
                if [a, b].contains(&ground_shape) && [a, b].contains(&sphere_shape) {
                    saw_expected_pair.store(true, Ordering::Relaxed);
                }
                false
            }
        })
        .unwrap();

    for _ in 0..90 {
        world.step(1.0 / 60.0, 4).unwrap().into_result().unwrap();
    }

    assert!(calls.load(Ordering::Relaxed) > 0);
    assert!(saw_expected_pair.load(Ordering::Relaxed));
    assert!(world.contact_events().unwrap().begin.is_empty());

    world.clear_custom_filter().unwrap();
}

#[test]
fn creation_transaction_contact_creation_filter_observes_published_shapes() {
    let foundation = foundation();
    let mut world = foundation.create_world(foundation.world_def()).unwrap();
    let first_body = world.create_body(foundation.body_def()).unwrap();
    let first_shape = world
        .create_sphere_shape(
            first_body,
            &foundation
                .shape_def_builder()
                .enable_custom_filtering(true)
                .invoke_contact_creation(true)
                .build(),
            &Sphere::new(Vec3::ZERO, 1.0),
        )
        .unwrap();

    let expected_second = Arc::new(Mutex::new(None));
    let called_before_publish = Arc::new(AtomicBool::new(false));
    let saw_published_pair = Arc::new(AtomicBool::new(false));
    world
        .set_custom_filter({
            let expected_second = Arc::clone(&expected_second);
            let called_before_publish = Arc::clone(&called_before_publish);
            let saw_published_pair = Arc::clone(&saw_published_pair);
            move |shape_a, shape_b| {
                let Some(second_shape) = *expected_second.lock().unwrap() else {
                    called_before_publish.store(true, Ordering::Relaxed);
                    return true;
                };
                if [shape_a, shape_b].contains(&first_shape)
                    && [shape_a, shape_b].contains(&second_shape)
                {
                    saw_published_pair.store(true, Ordering::Relaxed);
                }
                true
            }
        })
        .unwrap();

    let second_body = world
        .create_body(
            foundation
                .body_def_builder()
                .body_type(BodyType::Dynamic)
                .build(),
        )
        .unwrap();
    let second_shape = world
        .create_sphere_shape(
            second_body,
            &foundation
                .shape_def_builder()
                .density(1.0)
                .enable_custom_filtering(true)
                .invoke_contact_creation(true)
                .build(),
            &Sphere::new(Vec3::ZERO, 1.0),
        )
        .unwrap();
    assert!(!called_before_publish.load(Ordering::Relaxed));
    *expected_second.lock().unwrap() = Some(second_shape);

    world.step(1.0 / 60.0, 4).unwrap().into_result().unwrap();
    assert!(!called_before_publish.load(Ordering::Relaxed));
    assert!(saw_published_pair.load(Ordering::Relaxed));
}

#[test]
fn pre_solve_callback_is_invoked_and_can_disable_contacts_for_step() {
    let (mut world, ground_shape, sphere_shape) = contact_world();
    let calls = Arc::new(AtomicUsize::new(0));
    let saw_expected_pair = Arc::new(AtomicBool::new(false));

    world
        .set_pre_solve({
            let calls = Arc::clone(&calls);
            let saw_expected_pair = Arc::clone(&saw_expected_pair);
            move |a, b, point, normal| {
                calls.fetch_add(1, Ordering::Relaxed);
                if [a, b].contains(&ground_shape) && [a, b].contains(&sphere_shape) {
                    saw_expected_pair.store(true, Ordering::Relaxed);
                }
                assert!(point.validate().is_ok());
                assert!(normal.is_valid());
                false
            }
        })
        .unwrap();

    for _ in 0..90 {
        world.step(1.0 / 60.0, 4).unwrap().into_result().unwrap();
    }

    assert!(calls.load(Ordering::Relaxed) > 0);
    assert!(saw_expected_pair.load(Ordering::Relaxed));
    world.clear_pre_solve().unwrap();
}

#[test]
fn clearing_pre_solve_keeps_the_ccd_fallback_installed() {
    let foundation = foundation();
    let mut world = foundation
        .create_world(foundation.world_def_builder().gravity(Vec3::ZERO).build())
        .unwrap();
    let wall = world.create_body(foundation.body_def()).unwrap();
    world
        .create_hull_shape(
            wall,
            &foundation.shape_def(),
            &BoxHull::new(0.05, 4.0, 4.0).unwrap(),
        )
        .unwrap();
    let bullet = world
        .create_body(
            foundation
                .body_def_builder()
                .body_type(BodyType::Dynamic)
                .position([-5.0, 0.0, 0.0])
                .linear_velocity([600.0, 0.0, 0.0])
                .gravity_scale(0.0)
                .bullet(true)
                .build(),
        )
        .unwrap();
    world
        .create_sphere_shape(
            bullet,
            &foundation
                .shape_def_builder()
                .density(1.0)
                .enable_pre_solve_events(true)
                .build(),
            &Sphere::new(Vec3::ZERO, 0.2),
        )
        .unwrap();

    let calls = Arc::new(AtomicUsize::new(0));
    world
        .set_pre_solve({
            let calls = Arc::clone(&calls);
            move |_, _, _, _| {
                calls.fetch_add(1, Ordering::Relaxed);
                true
            }
        })
        .unwrap();
    world.step(1.0 / 60.0, 4).unwrap().into_result().unwrap();
    assert!(calls.load(Ordering::Relaxed) > 0);

    world.clear_pre_solve().unwrap();
    world
        .set_body_transform(bullet, [-5.0, 0.0, 0.0], Quat::IDENTITY)
        .unwrap();
    world
        .set_body_linear_velocity(bullet, [600.0, 0.0, 0.0])
        .unwrap();
    world.step(1.0 / 60.0, 4).unwrap().into_result().unwrap();
}

#[test]
fn callback_panic_is_caught_and_reported_after_step() {
    let (mut world, _, _) = contact_world();
    world
        .set_custom_filter(|_, _| panic!("custom filter panic"))
        .unwrap();

    let mut result = Ok(());
    for _ in 0..90 {
        result = world
            .step(1.0 / 60.0, 4)
            .and_then(boxddd::StepOutcome::into_result);
        if result == Err(Error::CallbackPanicked) {
            break;
        }
    }

    assert_eq!(result, Err(Error::CallbackPanicked));
}

#[test]
fn step_outcome_separates_native_advancement_from_callback_failure() {
    let (mut world, _, _) = contact_world();
    world
        .set_custom_filter(|_, _| panic!("custom filter outcome panic"))
        .unwrap();

    let outcome = (0..90)
        .find_map(|_| {
            let outcome = world
                .step(1.0 / 60.0, 4)
                .expect("native step should have advanced");
            outcome.post_step_error().is_some().then_some(outcome)
        })
        .expect("custom filter should have run");

    assert_eq!(outcome.post_step_error(), Some(&Error::CallbackPanicked));
    assert_eq!(outcome.into_result(), Err(Error::CallbackPanicked));

    world.clear_custom_filter().unwrap();
    let clean = world.step(1.0 / 60.0, 4).unwrap();
    assert_eq!(clean.post_step_error(), None);
    assert_eq!(clean.into_result(), Ok(()));
}

#[test]
fn post_step_provenance_commits_before_outcome_reports_failure() {
    let foundation = foundation();
    let (mut world, _, sphere_shape) = contact_world();
    let sphere_body = world.shape_body(sphere_shape).unwrap();
    for _ in 0..90 {
        world.step(1.0 / 60.0, 4).unwrap().into_result().unwrap();
        if !world.body_contacts(sphere_body).unwrap().is_empty() {
            break;
        }
    }
    assert!(!world.body_contacts(sphere_body).unwrap().is_empty());

    let second_body = world
        .create_body(
            foundation
                .body_def_builder()
                .body_type(BodyType::Dynamic)
                .position([2.0, 5.0, 0.0])
                .gravity_scale(0.0)
                .build(),
        )
        .unwrap();
    world
        .create_sphere_shape(
            second_body,
            &foundation
                .shape_def_builder()
                .density(1.0)
                .enable_custom_filtering(true)
                .build(),
            &Sphere::new(Vec3::ZERO, 0.5),
        )
        .unwrap();
    world
        .set_custom_filter(|_, _| panic!("custom filter outcome panic"))
        .unwrap();
    world
        .set_body_transform(second_body, [2.0, 0.25, 0.0], Quat::IDENTITY)
        .unwrap();

    let contact_id = world
        .body_contacts(sphere_body)
        .unwrap()
        .first()
        .map(|contact| contact.contact_id)
        .expect("settled contact should remain observable before the target step");
    world.set_body_awake(second_body, true).unwrap();
    let outcome = world.step(1.0 / 60.0, 4).unwrap();

    assert_eq!(outcome.post_step_error(), Some(&Error::CallbackPanicked));
    assert!(!world.contains_contact(contact_id).unwrap());
}

#[test]
fn step_outcome_outer_error_means_native_was_not_called() {
    let foundation = foundation();
    let mut world = foundation
        .create_world(foundation.world_def_builder().gravity(Vec3::ZERO).build())
        .unwrap();
    let body = world
        .create_body(
            foundation
                .body_def_builder()
                .body_type(BodyType::Dynamic)
                .linear_velocity([10.0, 0.0, 0.0])
                .build(),
        )
        .unwrap();
    let before = world.body_position(body).unwrap();
    for (dt, count) in [(-1.0, 4), (f32::NAN, 4), (0.01, 0), (0.01, 1025)] {
        assert_eq!(
            world.check_step_ready(dt, count).unwrap_err(),
            world.step(dt, count).unwrap_err()
        );
    }
    world.check_step_ready(1.0 / 60.0, 4).unwrap();
    world.check_step_ready(0.0, 1024).unwrap();
    assert_eq!(world.body_position(body).unwrap(), before);

    assert!(matches!(
        world.step(-1.0, 4),
        Err(Error::InvalidValue { .. })
    ));
    assert_eq!(world.body_position(body).unwrap(), before);
    assert!(matches!(
        world.step(1.0 / 60.0, -1),
        Err(Error::InvalidValue { .. })
    ));
    assert_eq!(world.body_position(body).unwrap(), before);

    crate::support::in_callback(|| {
        assert_eq!(
            world.check_step_ready(1.0 / 60.0, 4),
            Err(Error::InCallback)
        );
        assert_eq!(world.step(1.0 / 60.0, 4), Err(Error::InCallback));
    });
    assert_eq!(world.body_position(body).unwrap(), before);
}

#[test]
fn material_mix_callbacks_receive_user_material_ids() {
    let foundation = foundation();
    let mut world = foundation
        .create_world(
            foundation
                .world_def_builder()
                .gravity(Vec3::new(0.0, -10.0, 0.0))
                .build(),
        )
        .unwrap();
    let friction_calls = Arc::new(AtomicUsize::new(0));
    let restitution_calls = Arc::new(AtomicUsize::new(0));
    let saw_materials = Arc::new(AtomicBool::new(false));

    world
        .set_friction_callback({
            let friction_calls = Arc::clone(&friction_calls);
            let saw_materials = Arc::clone(&saw_materials);
            move |a, b| {
                friction_calls.fetch_add(1, Ordering::Relaxed);
                if [a.user_material_id, b.user_material_id].contains(&7)
                    && [a.user_material_id, b.user_material_id].contains(&11)
                {
                    saw_materials.store(true, Ordering::Relaxed);
                }
                0.25
            }
        })
        .unwrap();
    world
        .set_restitution_callback({
            let restitution_calls = Arc::clone(&restitution_calls);
            move |a, b| {
                restitution_calls.fetch_add(1, Ordering::Relaxed);
                a.coefficient.max(b.coefficient)
            }
        })
        .unwrap();

    let ground = world
        .create_body(
            foundation
                .body_def_builder()
                .position([0.0, -0.5, 0.0])
                .build(),
        )
        .unwrap();
    world
        .create_hull_shape(
            ground,
            &foundation
                .shape_def_builder()
                .friction(0.4)
                .user_material_id(11)
                .build(),
            &BoxHull::new(10.0, 0.5, 10.0).unwrap(),
        )
        .unwrap();
    let sphere = world
        .create_body(
            foundation
                .body_def_builder()
                .body_type(BodyType::Dynamic)
                .position([0.0, 2.0, 0.0])
                .build(),
        )
        .unwrap();
    world
        .create_sphere_shape(
            sphere,
            &foundation
                .shape_def_builder()
                .density(1.0)
                .friction(0.9)
                .restitution(0.1)
                .user_material_id(7)
                .build(),
            &Sphere::new([0.0, 0.0, 0.0], 0.5),
        )
        .unwrap();

    for _ in 0..90 {
        world.step(1.0 / 60.0, 4).unwrap().into_result().unwrap();
    }

    assert!(friction_calls.load(Ordering::Relaxed) > 0);
    assert!(restitution_calls.load(Ordering::Relaxed) > 0);
    assert!(saw_materials.load(Ordering::Relaxed));

    world.clear_friction_callback().unwrap();
    world.clear_restitution_callback().unwrap();
}

#[test]
fn material_mix_callback_panic_is_reported_after_step() {
    let (mut world, _, _) = contact_world();
    world
        .set_friction_callback(|_, _| panic!("friction mix panic"))
        .unwrap();

    let mut result = Ok(());
    for _ in 0..90 {
        result = world
            .step(1.0 / 60.0, 4)
            .and_then(boxddd::StepOutcome::into_result);
        if result == Err(Error::CallbackPanicked) {
            break;
        }
    }

    assert_eq!(result, Err(Error::CallbackPanicked));
    world.clear_friction_callback().unwrap();
}

#[test]
fn invalid_material_mix_reports_failure_without_panic() {
    for friction in [true, false] {
        for value in [-1.0, f32::NAN, f32::INFINITY] {
            let (mut world, _, _) = contact_world();
            if friction {
                world.set_friction_callback(move |_, _| value).unwrap();
            } else {
                world.set_restitution_callback(move |_, _| value).unwrap();
            }
            let failure =
                (0..90).find_map(|_| world.step(1.0 / 60.0, 4).unwrap().into_result().err());
            assert_eq!(failure, Some(Error::NativeFailure));
            world.clear_friction_callback().unwrap();
            world.clear_restitution_callback().unwrap();
            world.step(1.0 / 60.0, 4).unwrap().into_result().unwrap();
        }
    }
}

#[test]
fn callback_registration_respects_callback_guard() {
    let foundation = foundation();
    let mut world = foundation.create_world(foundation.world_def()).unwrap();
    crate::support::in_callback(|| {
        assert_eq!(
            world.set_custom_filter(|_, _| true).unwrap_err(),
            Error::InCallback
        );
        assert_eq!(
            world.set_pre_solve(|_, _, _, _| true).unwrap_err(),
            Error::InCallback
        );
        assert_eq!(
            world
                .set_friction_callback(|a, _| a.coefficient)
                .unwrap_err(),
            Error::InCallback
        );
        assert_eq!(
            world
                .set_restitution_callback(|a, _| a.coefficient)
                .unwrap_err(),
            Error::InCallback
        );
    });
}

#[test]
fn replacing_and_clearing_callbacks_retires_closures_immediately() {
    let foundation = foundation();
    let mut world = foundation.create_world(foundation.world_def()).unwrap();
    let first_drops = Arc::new(AtomicUsize::new(0));
    let second_drops = Arc::new(AtomicUsize::new(0));

    world
        .set_custom_filter({
            let probe = DropProbe(Arc::clone(&first_drops));
            move |_, _| {
                let _ = &probe;
                true
            }
        })
        .unwrap();
    assert_eq!(first_drops.load(Ordering::Relaxed), 0);

    world
        .set_custom_filter({
            let probe = DropProbe(Arc::clone(&second_drops));
            move |_, _| {
                let _ = &probe;
                true
            }
        })
        .unwrap();
    assert_eq!(first_drops.load(Ordering::Relaxed), 1);
    assert_eq!(second_drops.load(Ordering::Relaxed), 0);

    world.clear_custom_filter().unwrap();
    assert_eq!(second_drops.load(Ordering::Relaxed), 1);
}

#[test]
fn world_drop_retires_every_registered_callback() {
    let foundation = foundation();
    let custom_drops = Arc::new(AtomicUsize::new(0));
    let pre_solve_drops = Arc::new(AtomicUsize::new(0));
    let friction_drops = Arc::new(AtomicUsize::new(0));
    let restitution_drops = Arc::new(AtomicUsize::new(0));

    {
        let mut world = foundation.create_world(foundation.world_def()).unwrap();
        world
            .set_custom_filter({
                let probe = DropProbe(Arc::clone(&custom_drops));
                move |_, _| {
                    let _ = &probe;
                    true
                }
            })
            .unwrap();
        world
            .set_pre_solve({
                let probe = DropProbe(Arc::clone(&pre_solve_drops));
                move |_, _, _, _| {
                    let _ = &probe;
                    true
                }
            })
            .unwrap();
        world
            .set_friction_callback({
                let probe = DropProbe(Arc::clone(&friction_drops));
                move |a, _| {
                    let _ = &probe;
                    a.coefficient
                }
            })
            .unwrap();
        world
            .set_restitution_callback({
                let probe = DropProbe(Arc::clone(&restitution_drops));
                move |a, _| {
                    let _ = &probe;
                    a.coefficient
                }
            })
            .unwrap();
    }

    assert_eq!(custom_drops.load(Ordering::Relaxed), 1);
    assert_eq!(pre_solve_drops.load(Ordering::Relaxed), 1);
    assert_eq!(friction_drops.load(Ordering::Relaxed), 1);
    assert_eq!(restitution_drops.load(Ordering::Relaxed), 1);
}

#[test]
fn cleared_material_callbacks_release_their_registry_slot() {
    let foundation = foundation();
    let mut world = foundation.create_world(foundation.world_def()).unwrap();

    for _ in 0..64 {
        world.set_friction_callback(|a, _| a.coefficient).unwrap();
        world.clear_friction_callback().unwrap();
    }
}

#[test]
fn simultaneous_material_mix_callbacks_exceed_the_old_slot_limit() -> boxddd::Result<()> {
    let f = foundation();
    let mut worlds = Vec::new();
    for _ in 0..32 {
        let mut world = f.create_world(f.world_def())?;
        world.set_friction_callback(|a, _| a.coefficient)?;
        world.set_restitution_callback(|_, b| b.coefficient)?;
        worlds.push(world);
    }
    Ok(())
}

#[test]
fn invalid_friction_preserves_contacts_without_user_filter_or_pre_solve() -> boxddd::Result<()> {
    let (mut world, _, sphere) = contact_world();
    let body = world.shape_body(sphere)?;
    world.set_friction_callback(|_, _| -1.0)?;
    let mut reported = false;
    for _ in 0..120 {
        if let Some(error) = world.step(1.0 / 60.0, 4)?.post_step_error() {
            assert_eq!(error, &Error::NativeFailure);
            reported = true;
        }
        assert!(world.body_position(body)?.y > 0.0);
    }
    assert!(reported);
    assert!((world.body_position(body)?.y - 0.5).abs() < 0.02);
    Ok(())
}
