use boxddd::{BodyType, BoxHull, Error, Foundation, World};
use static_assertions::assert_not_impl_any;

assert_not_impl_any!(World: Send, Sync);

fn foundation() -> &'static Foundation {
    Foundation::initialize_default().unwrap()
}

fn populate_parallel_scene(world: &mut World) {
    let foundation = foundation();
    let ground = world
        .create_body(
            foundation
                .body_def_builder()
                .position([0.0, -1.0, 0.0])
                .build(),
        )
        .unwrap();
    world
        .create_hull_shape(
            ground,
            &foundation.shape_def(),
            &BoxHull::new(30.0, 0.5, 30.0).unwrap(),
        )
        .unwrap();

    let shape_def = foundation
        .shape_def_builder()
        .density(1.0)
        .friction(0.4)
        .build();
    for x in 0..12 {
        for z in 0..12 {
            let body = world
                .create_body(
                    foundation
                        .body_def_builder()
                        .body_type(BodyType::Dynamic)
                        .position([(x as f32 - 6.0) * 0.8, 3.0, (z as f32 - 6.0) * 0.8])
                        .build(),
                )
                .unwrap();
            world
                .create_hull_shape(body, &shape_def, &BoxHull::cube(0.35).unwrap())
                .unwrap();
        }
    }
}

#[test]
fn pull_dispatch_is_scoped_and_recoverable() {
    let f = foundation();
    let mut def = f.world_def();
    def.worker_count = 3;
    let mut world = f.create_world(def).unwrap();
    populate_parallel_scene(&mut world);
    let mut count = 0;
    let outcome = world
        .step_with_tasks(1.0 / 60.0, 4, |batch| {
            count += batch.len();
            for join in batch.join_tasks() {
                assert_eq!(join, boxddd::TaskType::TreeRebuild);
            }
            std::thread::scope(|scope| {
                for task in batch {
                    scope.spawn(move || task.run());
                }
            });
        })
        .unwrap();
    assert!(outcome.is_ok());
    assert!(count > 0);
    let outcome = world
        .step_with_tasks(1.0 / 60.0, 4, |mut batch| {
            let _unrun = batch.next();
            panic!("scheduler failure");
        })
        .unwrap();
    assert_eq!(outcome.into_result(), Err(Error::CallbackPanicked));
    world
        .step_with_tasks(1.0 / 60.0, 4, |_| {})
        .unwrap()
        .into_result()
        .unwrap();
    world.step(1.0 / 60.0, 4).unwrap().into_result().unwrap();
    assert!(world.counters().unwrap().task_count > 0);
}

#[test]
fn scoped_and_skipped_tasks_match_native_advancement() -> boxddd::Result<()> {
    fn scene(workers: u32) -> boxddd::Result<(World, boxddd::BodyId)> {
        let f = foundation();
        let mut world = f.create_world(f.world_def_builder().worker_count(workers).build())?;
        let body = world.create_body(f.body_def_builder().body_type(BodyType::Dynamic).build())?;
        world.create_hull_shape(body, &f.shape_def(), &BoxHull::cube(0.5)?)?;
        Ok((world, body))
    }
    let (mut serial, a) = scene(1)?;
    let (mut pull, b) = scene(3)?;
    for (i, dt) in [0.0, 0.01, 0.02, 0.03].into_iter().enumerate() {
        serial.step(dt, 4)?.into_result()?;
        pull.step_with_tasks(dt, 4, |batch| {
            if i % 2 == 0 {
                let _unrun = std::mem::ManuallyDrop::new(batch);
                return;
            }
            std::thread::scope(|scope| {
                scope.spawn(move || batch.for_each(boxddd::Task::run));
            });
        })?
        .into_result()?;
        assert_eq!(serial.body(a)?.position()?, pull.body(b)?.position()?);
        assert_eq!(
            serial.body(a)?.linear_velocity()?,
            pull.body(b)?.linear_velocity()?
        );
    }
    Ok(())
}

fn overlapping_pair() -> boxddd::Result<(World, boxddd::BodyId)> {
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    let fixed = world.create_body(f.body_def())?;
    let body = world.create_body(
        f.body_def_builder()
            .body_type(BodyType::Dynamic)
            .position([0.0, 0.75, 0.0])
            .build(),
    )?;
    let shape = f
        .shape_def_builder()
        .enable_custom_filtering(true)
        .enable_pre_solve_events(true)
        .build();
    for id in [fixed, body] {
        world.create_sphere_shape(id, &shape, &boxddd::Sphere::new([0.0; 3], 0.5))?;
    }
    Ok((world, body))
}

#[test]
fn dispatch_panic_preserves_serial_collision_response() -> boxddd::Result<()> {
    let (mut serial, a) = overlapping_pair()?;
    let (mut pull, b) = overlapping_pair()?;
    serial.step(1.0 / 60.0, 4)?.into_result()?;
    let outcome = pull.step_with_tasks(1.0 / 60.0, 4, |_| panic!("dispatcher panic"))?;
    assert_eq!(outcome.post_step_error(), Some(&Error::CallbackPanicked));
    assert_eq!(serial.counters()?.contact_count, 1);
    assert_eq!(
        pull.counters()?.contact_count,
        serial.counters()?.contact_count
    );
    assert_eq!(pull.body(b)?.position()?, serial.body(a)?.position()?);
    assert_eq!(
        pull.body(b)?.linear_velocity()?,
        serial.body(a)?.linear_velocity()?
    );
    Ok(())
}

#[test]
fn worker_filter_drop_releases_world_before_task_returns() {
    super::callback_reentrancy::run_isolated(
        "pull_tasks::worker_filter_drop_releases_world_before_task_returns",
        || {
            use boxddd_sys::ffi;
            use std::cell::RefCell;
            use std::sync::{
                Arc,
                atomic::{AtomicBool, Ordering},
            };
            thread_local! {
                static VICTIM: RefCell<Option<World>> = const { RefCell::new(None) };
            }
            let f = foundation();
            let baseline = f.activity();
            let count = unsafe { ffi::b3GetWorldCount() };
            let (mut world, _) = overlapping_pair()?;
            let dropped = Arc::new(AtomicBool::new(false));
            let observed = Arc::clone(&dropped);
            world.set_custom_filter(move |_, _| {
                let victim = VICTIM.take().expect("worker owns independent world");
                drop(victim);
                observed.store(true, Ordering::Relaxed);
                true
            })?;
            let mut recording = boxddd::Recording::new()?;
            let mut session = world.record(&mut recording)?;
            session
                .world()
                .step_with_tasks(1.0 / 60.0, 4, |batch| {
                    std::thread::scope(|scope| {
                        scope.spawn(move || {
                            for task in batch {
                                if task.task_type() == boxddd::TaskType::Pairs {
                                    VICTIM.set(Some(f.create_world(f.world_def()).unwrap()));
                                }
                                task.run();
                                drop(VICTIM.take());
                                assert_eq!(unsafe { ffi::b3GetWorldCount() }, count + 1);
                                assert_eq!(
                                    f.activity().ordinary_owners,
                                    baseline.ordinary_owners + 1
                                );
                            }
                        });
                    });
                })?
                .into_result()?;
            assert!(dropped.load(Ordering::Relaxed));
            session.finish()?;
            drop(world);
            assert_eq!(unsafe { ffi::b3GetWorldCount() }, count);
            assert_eq!(f.activity(), baseline);
            let _player = f.create_replay_player(recording.bytes()?, 1)?;
            Ok(())
        },
    );
}

#[test]
fn both_step_apis_reject_invalid_sub_step_counts_before_dispatch() -> boxddd::Result<()> {
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    for count in [-1, 0, 1025, 32768, i32::MAX] {
        let expected = Error::InvalidValue {
            context: "world.step.sub_step_count",
            reason: boxddd::error::InvalidValueReason::OutOfRange,
        };
        assert_eq!(world.step(0.01, count).unwrap_err(), expected);
        assert_eq!(
            world
                .step_with_tasks(0.01, count, |_| panic!("invalid step dispatched"))
                .unwrap_err(),
            expected
        );
    }
    for count in [1, 1024] {
        world.step(0.01, count)?.into_result()?;
        world.step_with_tasks(0.01, count, |_| {})?.into_result()?;
    }
    Ok(())
}
