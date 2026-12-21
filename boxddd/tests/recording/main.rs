use boxddd::error::InvalidValueReason;
use boxddd::{
    Aabb, BodyType, BoxHull, DebugDrawOptions, Error, Foundation, QueryFilter, Recording, Sphere,
    Vec3,
};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

fn replay_test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

fn foundation() -> &'static Foundation {
    Foundation::initialize_default().unwrap()
}

fn record_basic_scene(frame_count: usize) -> Recording {
    let foundation = foundation();
    let mut world = foundation
        .create_world(
            foundation
                .world_def_builder()
                .gravity([0.0, -10.0, 0.0])
                .build(),
        )
        .unwrap();
    let mut recording = Recording::new().unwrap();
    let mut session = world.record(&mut recording).unwrap();

    let ground = session
        .world()
        .create_body(
            foundation
                .body_def_builder()
                .position([0.0, -1.0, 0.0])
                .build(),
        )
        .unwrap();
    session
        .world()
        .create_hull_shape(
            ground,
            &foundation.shape_def(),
            &BoxHull::new(10.0, 0.5, 10.0).unwrap(),
        )
        .unwrap();
    let body = session
        .world()
        .create_body(
            foundation
                .body_def_builder()
                .body_type(BodyType::Dynamic)
                .position([0.0, 2.0, 0.0])
                .build(),
        )
        .unwrap();
    session
        .world()
        .create_sphere_shape(
            body,
            &foundation.shape_def_builder().density(1.0).build(),
            &Sphere::new([0.0, 0.0, 0.0], 0.25),
        )
        .unwrap();

    for _ in 0..frame_count {
        session
            .world()
            .step(1.0 / 60.0, 4)
            .unwrap()
            .into_result()
            .unwrap();
    }
    session.finish().unwrap();
    recording
}

fn temp_recording_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("boxddd-{name}-{}.b3rec", std::process::id()))
}

#[test]
fn recording_round_trips_and_player_controls_work() {
    let _guard = replay_test_lock();
    let recording = record_basic_scene(8);
    assert!(!recording.is_empty().unwrap());
    assert!(recording.bytes().unwrap().len() > 128);
    let foundation = foundation();
    assert!(foundation.validate_replay(&recording, 1).unwrap());

    let mut player = foundation.create_replay_player(&recording, 1).unwrap();
    assert_eq!(player.frame().unwrap(), 0);
    assert!(player.frame_count().unwrap() >= 8);
    let info = player.info().unwrap();
    assert_eq!(info.frame_count, player.frame_count().unwrap());
    assert_eq!(info.sub_step_count, 4);
    assert_eq!(info.worker_count, 1);

    assert!(player.step_frame().unwrap());
    assert_eq!(player.frame().unwrap(), 1);
    player.seek_frame(player.frame_count().unwrap()).unwrap();
    assert_eq!(player.frame().unwrap(), player.frame_count().unwrap());
    assert!(!player.step_frame().unwrap());
    assert!(player.is_at_end().unwrap());
    assert!(!player.has_diverged().unwrap());
    assert_eq!(player.diverge_frame().unwrap(), None);
    assert!(player.body_count().unwrap() >= 2);
    assert!(player.body_id(0).unwrap().is_some());

    player.restart().unwrap();
    assert_eq!(player.frame().unwrap(), 0);
    assert!(!player.is_at_end().unwrap());
    assert!(!player.is_at_pre_step().unwrap());
    player.sub_step_frame().unwrap();
    assert!(player.is_at_pre_step().unwrap());
    player.sub_step_frame().unwrap();
    assert!(!player.is_at_pre_step().unwrap());
    let world_id = player.world_id();
    player.seek_frame(1).unwrap();
    player.restart().unwrap();
    assert_eq!(player.world_id(), world_id);

    player.set_worker_count(1).unwrap();
    player.set_keyframe_policy(256 * 1024, 4).unwrap();
    assert_eq!(player.keyframe_budget().unwrap(), 256 * 1024);
    assert_eq!(player.keyframe_min_interval().unwrap(), 4);
    assert!(player.keyframe_interval().unwrap() >= 4);
    assert!(player.keyframe_bytes().unwrap() <= player.keyframe_budget().unwrap());
}

#[test]
fn replay_ccd_allows_missing_pre_solve_callback() {
    let _guard = replay_test_lock();
    let foundation = foundation();
    let mut world = foundation
        .create_world(foundation.world_def_builder().gravity(Vec3::ZERO).build())
        .unwrap();
    let mut recording = Recording::new().unwrap();
    let mut session = world.record(&mut recording).unwrap();

    let wall = session.world().create_body(foundation.body_def()).unwrap();
    session
        .world()
        .create_hull_shape(
            wall,
            &foundation.shape_def(),
            &BoxHull::new(0.05, 4.0, 4.0).unwrap(),
        )
        .unwrap();
    let bullet = session
        .world()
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
    session
        .world()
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
    session
        .world()
        .step(1.0 / 60.0, 4)
        .unwrap()
        .into_result()
        .unwrap();
    session.finish().unwrap();
    drop(world);

    assert!(foundation.validate_replay(&recording, 1).unwrap());
    let mut player = foundation.create_replay_player(&recording, 1).unwrap();
    assert!(player.step_frame().unwrap());
}

#[test]
fn invalid_recording_length_scales_are_rejected_before_native_entry() {
    const LENGTH_SCALE_OFFSET: usize = 12;

    let _guard = replay_test_lock();
    let recording = record_basic_scene(1);
    // SAFETY: each invalid scale or short header fails Rust preflight
    // before any operation could be dispatched.
    let valid_bytes = recording.to_vec().unwrap();

    for (length_units, reason) in [
        (0.0, InvalidValueReason::OutOfRange),
        (-1.0, InvalidValueReason::OutOfRange),
        (f32::from_bits(1), InvalidValueReason::OutOfRange),
        (f32::MIN_POSITIVE, InvalidValueReason::OutOfRange),
        (f32::MAX, InvalidValueReason::OutOfRange),
        (f32::NAN, InvalidValueReason::NonFinite),
        (f32::INFINITY, InvalidValueReason::NonFinite),
    ] {
        let mut bytes = valid_bytes.clone();
        bytes[LENGTH_SCALE_OFFSET..LENGTH_SCALE_OFFSET + std::mem::size_of::<f32>()]
            .copy_from_slice(&length_units.to_le_bytes());
        let expected = Error::InvalidValue {
            context: "recording.length_scale",
            reason,
        };

        assert_eq!(
            unsafe { foundation().create_replay_player_from_bytes(&bytes, 1) }.unwrap_err(),
            expected
        );
        assert_eq!(
            unsafe { foundation().validate_replay_bytes(&bytes, 1) }.unwrap_err(),
            expected
        );
    }

    assert_eq!(
        unsafe { foundation().create_replay_player_from_bytes(&valid_bytes[..47], 1) }.unwrap_err(),
        Error::InvalidValue {
            context: "recording.replay_bytes",
            reason: InvalidValueReason::Malformed,
        }
    );
}

#[test]
fn recording_can_be_saved_loaded_and_validated_from_bytes() {
    let _guard = replay_test_lock();
    let foundation = foundation();
    let recording = record_basic_scene(4);
    let bytes = recording.to_vec().unwrap();
    // SAFETY: bytes is an unmodified copy from this build's recorder.
    assert!(unsafe { foundation.validate_replay_bytes(&bytes, 1) }.unwrap());

    let path = temp_recording_path("roundtrip");
    let _ = std::fs::remove_file(&path);
    recording.save_to_file(&path).unwrap();
    // SAFETY: the file just saved contains the unmodified local recording.
    let loaded = unsafe { Recording::load_from_file(&path) }.unwrap();
    assert_eq!(loaded.bytes().unwrap(), bytes.as_slice());
    assert!(foundation.validate_replay(&loaded, 1).unwrap());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn unfinished_session_stops_recording_before_world_drop() {
    let _guard = replay_test_lock();
    let foundation = foundation();
    let mut recording = Recording::new().unwrap();
    let mut world = foundation.create_world(foundation.world_def()).unwrap();
    {
        let mut session = world.record(&mut recording).unwrap();
        let body = session
            .world()
            .create_body(
                foundation
                    .body_def_builder()
                    .body_type(BodyType::Dynamic)
                    .build(),
            )
            .unwrap();
        session
            .world()
            .create_sphere_shape(
                body,
                &foundation.shape_def_builder().density(1.0).build(),
                &Sphere::new([0.0, 0.0, 0.0], 0.25),
            )
            .unwrap();
        session
            .world()
            .step(1.0 / 60.0, 4)
            .unwrap()
            .into_result()
            .unwrap();
    }

    assert!(!recording.bytes().unwrap().is_empty());
    assert_eq!(
        foundation.validate_replay(&recording, 1).unwrap_err(),
        Error::FoundationBusy
    );
    drop(world);
    assert!(foundation.validate_replay(&recording, 1).unwrap());
}

#[test]
fn forgotten_session_cannot_leave_a_dangling_native_recording() {
    let _guard = replay_test_lock();
    let foundation = foundation();
    let mut world = foundation.create_world(foundation.world_def()).unwrap();
    let mut recording = Recording::new().unwrap();
    let session = world.record(&mut recording).unwrap();
    std::mem::forget(session);

    assert_eq!(recording.bytes().unwrap_err(), Error::RecordingInUse);
    assert_eq!(
        foundation.create_replay_player(&recording, 1).unwrap_err(),
        Error::RecordingInUse
    );
    assert_eq!(
        foundation.validate_replay(&recording, 1),
        Err(Error::RecordingInUse)
    );
    let mut replacement = Recording::new().unwrap();
    assert_eq!(
        world.record(&mut replacement).unwrap_err(),
        Error::RecordingInUse
    );
    drop(recording);

    world.step(1.0 / 60.0, 4).unwrap().into_result().unwrap();
    world.record(&mut replacement).unwrap().finish().unwrap();
    assert!(!replacement.is_empty().unwrap());
}

#[test]
fn world_drop_detaches_a_forgotten_recording_session() {
    let _guard = replay_test_lock();
    let foundation = foundation();
    let mut world = foundation.create_world(foundation.world_def()).unwrap();
    let mut recording = Recording::new().unwrap();
    let session = world.record(&mut recording).unwrap();
    std::mem::forget(session);

    drop(world);

    assert!(!recording.is_empty().unwrap());
    assert!(foundation.validate_replay(&recording, 1).unwrap());
}

#[test]
fn malformed_recordings_fail_without_panicking() {
    const RECORDING_HEADER_BYTES: usize = 48;

    let _guard = replay_test_lock();
    foundation();
    // SAFETY: invalid magic, missing headers and invalid worker counts are
    // all rejected before native dispatch.
    let mut malformed = [0_u8; 64];
    malformed[12..16].copy_from_slice(&1.0_f32.to_le_bytes());
    let expected_malformed = Error::InvalidValue {
        context: "recording.replay_bytes",
        reason: InvalidValueReason::Malformed,
    };
    assert_eq!(
        unsafe { foundation().create_replay_player_from_bytes(&malformed, 1) }.unwrap_err(),
        expected_malformed
    );
    assert_eq!(
        unsafe { foundation().validate_replay_bytes(&malformed, 1) }.unwrap_err(),
        expected_malformed
    );
    assert_eq!(
        unsafe { foundation().validate_replay_bytes(&[], 1) }.unwrap_err(),
        Error::InvalidValue {
            context: "recording.replay_bytes",
            reason: InvalidValueReason::Malformed,
        }
    );
    assert_eq!(
        unsafe { foundation().create_replay_player_from_bytes(&malformed, 0) }.unwrap_err(),
        Error::InvalidValue {
            context: "rec_player.worker_count",
            reason: InvalidValueReason::OutOfRange,
        }
    );

    let recording = record_basic_scene(1);
    let mut corrupt_snapshot = recording.to_vec().unwrap();
    // SAFETY: corrupt only the magic of the initial snapshot following the
    // 48-byte header. Box3D rejects this before replay dispatch.
    corrupt_snapshot[RECORDING_HEADER_BYTES..64].fill(0);
    assert_eq!(
        unsafe { foundation().create_replay_player_from_bytes(&corrupt_snapshot, 1) }.unwrap_err(),
        Error::NativeFailure
    );
}

#[test]
fn replay_exposes_recorded_queries_and_draws_them() {
    let _guard = replay_test_lock();
    let foundation = foundation();
    let mut world = foundation.create_world(foundation.world_def()).unwrap();
    let body = world
        .create_body(
            foundation
                .body_def_builder()
                .position([0.0, 0.0, 0.0])
                .build(),
        )
        .unwrap();
    world
        .create_sphere_shape(
            body,
            &foundation.shape_def(),
            &Sphere::new([0.0, 0.0, 0.0], 0.5),
        )
        .unwrap();
    let mut recording = Recording::new().unwrap();
    let mut session = world.record(&mut recording).unwrap();

    let aabb = Aabb {
        lower_bound: Vec3::new(-1.0, -1.0, -1.0),
        upper_bound: Vec3::new(1.0, 1.0, 1.0),
    };
    for _ in 0..3 {
        let hits = session
            .world()
            .overlap_aabb(aabb, QueryFilter::new().id(42))
            .unwrap();
        assert_eq!(hits.len(), 1);
        session
            .world()
            .step(1.0 / 60.0, 4)
            .unwrap()
            .into_result()
            .unwrap();
    }
    session.finish().unwrap();
    drop(world);

    let mut player = foundation.create_replay_player(&recording, 1).unwrap();
    player.seek_frame(1).unwrap();
    assert_eq!(player.frame_query_count().unwrap(), 1);
    let query = player.frame_query(0).unwrap();
    assert_eq!(query.id, 42);
    assert_eq!(query.hit_count, 1);
    let hit = player.frame_query_hit(0, 0).unwrap();
    let _shape_id = hit.shape_id;

    let commands = player
        .draw_frame_queries_collect(DebugDrawOptions::default(), None, None)
        .unwrap();
    assert!(!commands.is_empty());
    let mut previous = commands.clone();
    assert!(
        player
            .draw_frame_queries_collect_into(&mut previous, Default::default(), Some(1), None)
            .is_err()
    );
    assert_eq!(previous, commands);
}

mod determinism;

#[test]
fn dispatch_defers_forgotten_recording_destruction_until_step_end() -> boxddd::Result<()> {
    let _guard = replay_test_lock();
    let f = foundation();
    for panic_after_drop in [false, true] {
        let mut world = f.create_world(f.world_def())?;
        let body = world.create_body(f.body_def_builder().body_type(BodyType::Dynamic).build())?;
        world.create_sphere_shape(body, &f.shape_def(), &Sphere::new(Vec3::ZERO, 0.5))?;
        let mut recording = Recording::new()?;
        std::mem::forget(world.record(&mut recording)?);
        let mut recording = Some(recording);
        let mut reentry = None;
        let outcome = world.step_with_tasks(1.0 / 60.0, 4, |_| {
            drop(recording.take());
            reentry = Recording::new().err();
            if panic_after_drop {
                panic!("dispatch failed after drop");
            }
        })?;
        assert!(recording.is_none());
        assert_eq!(reentry, Some(Error::InCallback));
        assert_eq!(
            outcome.post_step_error(),
            panic_after_drop.then_some(&Error::CallbackPanicked)
        );
        let mut replacement = Recording::new()?;
        let mut session = world.record(&mut replacement)?;
        session.world().step(1.0 / 60.0, 4)?.into_result()?;
        session.finish()?;
        assert!(!replacement.is_empty()?);
    }
    Ok(())
}

#[test]
fn swapped_session_stops_only_the_original_attachment() -> boxddd::Result<()> {
    let _guard = replay_test_lock();
    let f = foundation();
    for finish in [false, true] {
        let mut world = f.create_world(f.world_def())?;
        let mut other = f.create_world(f.world_def())?;
        let mut first = Recording::new()?;
        let mut second = Recording::new()?;
        std::mem::forget(other.record(&mut second)?);
        let mut session = world.record(&mut first)?;
        let mut original = std::mem::replace(session.world(), other);
        if finish {
            session.finish()?;
        } else {
            drop(session);
        }
        assert!(!first.is_empty()?);
        assert_eq!(second.len(), Err(Error::RecordingInUse));
        original.record(&mut first)?.finish()?;
        drop(second);
        world.record(&mut first)?.finish()?;
    }
    Ok(())
}

#[test]
fn replay_clears_unused_hit_fields_on_first_use_and_after_a_cast() -> boxddd::Result<()> {
    use boxddd::{Capsule, DebugDrawCommand, Pos, RecQueryType, ShapeProxy};
    let _guard = replay_test_lock();
    let f = foundation();
    for first in [RecQueryType::OverlapAabb, RecQueryType::OverlapShape] {
        let mut world = f.create_world(f.world_def())?;
        let body = world.create_body(f.body_def())?;
        let shape =
            world.create_sphere_shape(body, &f.shape_def(), &Sphere::new(Vec3::ZERO, 1.0))?;
        let bounds = world.shape_aabb(shape)?;
        let proxy = ShapeProxy::sphere(0.25)?;
        let filter = QueryFilter::default();
        let mut recording = Recording::new()?;
        let mut session = world.record(&mut recording)?;
        let w = session.world();
        let hits = if first == RecQueryType::OverlapShape {
            w.overlap_shape(Pos::ZERO, &proxy, filter)?
        } else {
            w.overlap_aabb(bounds, filter)?
        };
        assert_eq!(hits.len(), 1);
        assert_eq!(w.cast_ray([-2., 0., 0.], [4., 0., 0.], filter)?.len(), 1);
        assert_eq!(w.overlap_aabb(bounds, filter)?.len(), 1);
        let mover = Capsule::new([1.25, -1., 0.], [1.25, 1., 0.], 0.5);
        let planes = w.collide_mover(Pos::ZERO, &mover, filter)?;
        assert_eq!(planes.len(), 1);
        w.step(1.0 / 60.0, 4)?.into_result()?;
        session.finish()?;
        drop(world);

        let mut player = f.create_replay_player(&recording, 1)?;
        assert!(player.step_frame()?);
        assert_eq!(player.frame_query_count()?, 4);
        let ray = player.frame_query_hit(1, 0)?;
        assert_ne!(ray.point, Pos::ZERO);
        assert_ne!(ray.normal, Vec3::ZERO);
        assert!(ray.fraction > 0.0);
        for (index, kind) in [
            (0, first),
            (2, RecQueryType::OverlapAabb),
            (3, RecQueryType::CollideMover),
        ] {
            let query = player.frame_query(index)?;
            assert_eq!(query.query_type, kind);
            assert_eq!(query.hit_count, 1);
            let hit = player.frame_query_hit(index, 0)?;
            assert_eq!(hit.shape_id, ray.shape_id);
            assert_eq!(hit.point, Pos::ZERO);
            assert_eq!(hit.normal, Vec3::ZERO);
            assert_eq!(hit.fraction, 0.0);
        }
        // The native hit accessor omits planes. Replay draws a 0.2-unit segment
        // along each recorded plane normal, starting at the contact point.
        let commands = player.draw_frame_queries_collect(Default::default(), Some(3), None)?;
        assert_eq!(planes[0].plane.normal, Vec3::X);
        assert_eq!(planes[0].plane.offset, 0.25);
        assert!(commands.iter().any(|cmd| matches!(cmd,
            DebugDrawCommand::Segment {p1,p2,..} if *p1 == Pos::from(planes[0].point) && (p2.x - p1.x - 0.2).abs() < 1e-5 && p2.y == p1.y && p2.z == p1.z
        )));
    }
    Ok(())
}

// Each frame adds one body and one ray that can only hit that new body.
fn record_body_and_ray_per_frame() -> boxddd::Result<Recording> {
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    let mut recording = Recording::new()?;
    let mut session = world.record(&mut recording)?;
    for frame in 1..=4 {
        let w = session.world();
        let y = 3. * frame as f32;
        let body = w.create_body(f.body_def_builder().position([0., y, 0.]).build())?;
        let shape = w.create_sphere_shape(body, &f.shape_def(), &Sphere::new(Vec3::ZERO, 1.))?;
        let hits = w.cast_ray([-2., y, 0.], [4., 0., 0.], QueryFilter::new().id(frame))?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].shape_id, shape);
        w.step(1. / 60., 4)?.into_result()?;
    }
    session.finish()?;
    Ok(recording)
}

#[test]
fn seeking_current_frame_rolls_back_pre_step_creations() -> boxddd::Result<()> {
    let _guard = replay_test_lock();
    let recording = record_body_and_ray_per_frame()?;
    let mut player = foundation().create_replay_player(&recording, 1)?;
    player.set_keyframe_policy(4 * 1024 * 1024, 1)?;
    for frame in [0, 2] {
        player.restart()?;
        for _ in 0..frame {
            assert!(player.step_frame()?);
        }
        if frame > 0 {
            assert!(player.keyframe_bytes()? > 0);
        }
        let queries = player.frame_query_count()?;
        assert_eq!(player.body_count()?, frame);
        player.sub_step_frame()?;
        assert_eq!(player.frame()?, frame);
        assert!(player.is_at_pre_step()?);
        assert_eq!(player.body_count()?, frame + 1);
        assert!(player.body_id(frame)?.is_some());
        assert_eq!(player.frame_query(0)?.id, (frame + 1) as u64);

        player.seek_frame(frame)?;
        assert_eq!(player.frame()?, frame);
        assert!(!player.is_at_pre_step()?);
        assert_eq!(player.body_count()?, frame);
        assert_eq!(player.body_id(frame)?, None);
        for index in 0..frame {
            assert!(player.body_id(index)?.is_some());
        }
        assert_eq!(player.frame_query_count()?, queries);
        if frame > 0 {
            assert_eq!(player.frame_query(0)?.id, frame as u64);
        }
        assert!(player.step_frame()?);
        assert_eq!(player.body_count()?, frame + 1);
        assert!(!player.has_diverged()?);
    }
    Ok(())
}

#[test]
fn stepping_or_seeking_forward_preserves_the_pre_step_ray() -> boxddd::Result<()> {
    use boxddd::{Pos, RecPlayer, RecQueryType};
    let _guard = replay_test_lock();
    let recording = record_body_and_ray_per_frame()?;
    let mut player = foundation().create_replay_player(&recording, 1)?;
    let mut finish_frame =
        |advance: fn(&mut RecPlayer) -> boxddd::Result<()>| -> boxddd::Result<_> {
            player.restart()?;
            player.sub_step_frame()?;
            assert_eq!(player.frame()?, 0);
            assert!(player.is_at_pre_step()?);
            assert_eq!(player.frame_query_count()?, 1);
            let query = player.frame_query(0)?;
            assert_eq!(query.query_type, RecQueryType::CastRay);
            assert_eq!(query.hit_count, 1);
            let before = player.frame_query_hit(0, 0)?;
            assert_eq!(before.point, Pos::new(-1., 3., 0.));
            assert_eq!(before.fraction, 0.25);
            advance(&mut player)?;
            assert_eq!(player.frame()?, 1);
            assert!(!player.is_at_pre_step()?);
            assert_eq!(player.frame_query_count()?, 1);
            assert_eq!(player.frame_query(0)?, query);
            let hit = player.frame_query_hit(0, 0)?;
            // Replay transitions invalidate opaque handles. Compare the recorded geometry.
            let geometry = (hit.point, hit.normal, hit.fraction);
            assert_eq!(geometry, (before.point, before.normal, before.fraction));
            Ok((query, geometry))
        };
    let stepped = finish_frame(|player| {
        assert!(player.step_frame()?);
        Ok(())
    })?;
    assert_eq!(finish_frame(RecPlayer::sub_step_frame)?, stepped);
    assert_eq!(finish_frame(|player| player.seek_frame(1))?, stepped);
    Ok(())
}

#[test]
fn replay_preserves_the_final_ray_at_eof_and_on_seek() -> boxddd::Result<()> {
    let _guard = replay_test_lock();
    let foundation = foundation();
    let mut world = foundation.create_world(foundation.world_def())?;
    let body = world.create_body(foundation.body_def())?;
    let shape =
        world.create_sphere_shape(body, &foundation.shape_def(), &Sphere::new(Vec3::ZERO, 1.))?;
    let mut recording = Recording::new()?;
    let mut session = world.record(&mut recording)?;
    let hits = session
        .world()
        .cast_ray([-2., 0., 0.], [4., 0., 0.], QueryFilter::new().id(42))?;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].shape_id, shape);
    session.world().step(1. / 60., 4)?.into_result()?;
    session.finish()?;
    drop(world);

    for sub_step in [false, true] {
        let mut player = foundation.create_replay_player(&recording, 1)?;
        if sub_step {
            player.sub_step_frame()?;
        } else {
            assert!(player.step_frame()?);
        }
        let check_ray = |player: &boxddd::RecPlayer| -> boxddd::Result<()> {
            assert_eq!(player.frame()?, 1);
            assert_eq!(player.frame_query_count()?, 1);
            assert_eq!(player.frame_query(0)?.id, 42);
            assert_eq!(player.frame_query_hit(0, 0)?.fraction, 0.25);
            Ok(())
        };
        check_ray(&player)?;
        if sub_step {
            player.sub_step_frame()?;
        } else {
            assert!(!player.step_frame()?);
        }
        assert!(player.is_at_end()?);
        check_ray(&player)?;
        player.seek_frame(1)?;
        check_ray(&player)?;
    }
    Ok(())
}

#[test]
fn live_shape_snapshots_are_independent_of_resource_addresses() -> boxddd::Result<()> {
    use boxddd::{Compound, HeightField, Hull, MeshData, SurfaceMaterial};
    const CASE: &str = "BOXDDD_SNAPSHOT_ALLOCATION";
    if let Ok(allocation) = std::env::var(CASE) {
        let foundation = foundation();
        let _extra = (allocation == "extra")
            .then(|| Hull::from_points([Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z], 4))
            .transpose()?;
        let mut world = foundation.create_world(foundation.world_def())?;
        let body = world.create_body(foundation.body_def())?;
        let def = foundation.shape_def();
        let hull = Hull::from_points([Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z], 4)?;
        world.create_created_hull_shape(body, &def, &hull)?;
        let mesh = MeshData::box_mesh(Vec3::ZERO, [1.; 3], true)?;
        world.create_mesh_shape(body, &def, mesh, [1.; 3])?;
        let field = HeightField::grid(2, 3, [1.; 3], false)?;
        world.create_height_field_shape(body, &def, field)?;
        let compound =
            Compound::single_sphere(Sphere::new(Vec3::ZERO, 0.5), SurfaceMaterial::default())?;
        world.create_compound_shape(body, &def, compound)?;
        let mut recording = Recording::new()?;
        let mut session = world.record(&mut recording)?;
        session.world().step(1. / 60., 4)?.into_result()?;
        session.finish()?;
        println!("\nrecording={:?}", recording.bytes()?);
        return Ok(());
    }

    let record_first_world = |allocation: &str| -> Vec<u8> {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "live_shape_snapshots_are_independent_of_resource_addresses",
                "--nocapture",
            ])
            .env(CASE, allocation)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).unwrap();
        let bytes = stdout
            .lines()
            .find_map(|line| line.strip_prefix("recording="))
            .unwrap();
        serde_json::from_str(bytes).unwrap()
    };
    let first = record_first_world("normal");
    let second = record_first_world("extra");
    assert_eq!(first.len(), second.len());
    assert_eq!(
        first
            .iter()
            .zip(&second)
            .position(|(left, right)| left != right),
        None,
        "first differing byte"
    );
    Ok(())
}

#[test]
fn sensor_overlap_snapshots_are_byte_deterministic_and_replayable() -> boxddd::Result<()> {
    const CASE: &str = "BOXDDD_TEST_SENSOR_SNAPSHOT_CASE";
    if let Ok(case) = std::env::var(CASE) {
        let churn = if case == "poison" { 64 } else { 0 };
        let poison: Vec<Vec<u8>> = (0..churn).map(|i| vec![0xA5u8 ^ (i as u8); 128]).collect();
        std::hint::black_box(&poison);
        drop(poison);

        let f = foundation();
        let mut world = f.create_world(f.world_def_builder().gravity(Vec3::ZERO).build())?;
        let sensor_body = world.create_body(f.body_def())?;
        world.create_sphere_shape(
            sensor_body,
            &f.shape_def_builder()
                .sensor(true)
                .enable_sensor_events(true)
                .build(),
            &Sphere::new(Vec3::ZERO, 1.0),
        )?;
        let visitor_body =
            world.create_body(f.body_def_builder().body_type(BodyType::Dynamic).build())?;
        world.create_sphere_shape(
            visitor_body,
            &f.shape_def_builder()
                .density(1.0)
                .enable_sensor_events(true)
                .build(),
            &Sphere::new(Vec3::ZERO, 0.5),
        )?;
        world.step(1.0 / 60.0, 4)?.into_result()?;
        let mut begins = 0;
        world.with_sensor_events_view(|begin, _| begins = begin.count())?;
        assert_eq!(begins, 1);

        let mut recording = Recording::new()?;
        let mut session = world.record(&mut recording)?;
        session.world().step(1.0 / 60.0, 4)?.into_result()?;
        session.finish()?;
        let bytes = recording.bytes()?.to_vec();
        drop(world);
        let mut player = f.create_replay_player(&recording, 1)?;
        assert!(player.step_frame()?);
        println!("\nrecording={bytes:?}");
        return Ok(());
    }

    let record_first_world = |case: &str| -> Vec<u8> {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "sensor_overlap_snapshots_are_byte_deterministic_and_replayable",
                "--nocapture",
            ])
            .env(CASE, case)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).unwrap();
        let bytes = stdout
            .lines()
            .find_map(|line| line.strip_prefix("recording="))
            .unwrap();
        serde_json::from_str(bytes).unwrap()
    };

    let first = record_first_world("clean");
    let second = record_first_world("poison");
    assert_eq!(first.len(), second.len());
    assert_eq!(
        first
            .iter()
            .zip(&second)
            .position(|(left, right)| left != right),
        None,
        "first differing byte"
    );
    Ok(())
}

#[test]
fn collide_mover_with_128_shapes_before_final_step_replays_and_validates() -> boxddd::Result<()> {
    use boxddd::{Capsule, Pos, RecQueryType};
    let _guard = replay_test_lock();
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    let body = world.create_body(f.body_def())?;
    let shape_def = f.shape_def();
    for i in 0..128 {
        let angle = (i as f32) * (std::f32::consts::TAU / 128.0);
        let center = Vec3::new(1.25 * angle.cos(), 0.0, 1.25 * angle.sin());
        world.create_sphere_shape(body, &shape_def, &Sphere::new(center, 0.5))?;
    }

    let mut recording = Recording::new()?;
    let mut session = world.record(&mut recording)?;
    let mover = Capsule::new([0.0, -0.5, 0.0], [0.0, 0.5, 0.0], 1.0);
    let planes = session
        .world()
        .collide_mover(Pos::ZERO, &mover, QueryFilter::default())?;
    assert_eq!(planes.len(), 128);
    session.world().step(1.0 / 60.0, 4)?.into_result()?;
    session.finish()?;
    drop(world);

    assert!(f.validate_replay(&recording, 1)?);
    let mut player = f.create_replay_player(&recording, 1)?;
    assert!(player.step_frame()?);
    assert_eq!(player.frame()?, 1);
    assert!(!player.has_diverged()?);
    assert_eq!(player.frame_query_count()?, 1);
    let query = player.frame_query(0)?;
    assert_eq!(query.query_type, RecQueryType::CollideMover);
    assert_eq!(query.hit_count, 128);
    assert!(!player.step_frame()?);
    Ok(())
}

#[test]
fn trailing_queries_after_final_step_preserve_last_committed_frame_queries() -> boxddd::Result<()> {
    use boxddd::RecQueryType;
    let _guard = replay_test_lock();
    let f = foundation();
    let mut world = f.create_world(f.world_def())?;
    let body = world.create_body(f.body_def())?;
    world.create_sphere_shape(body, &f.shape_def(), &Sphere::new(Vec3::ZERO, 1.0))?;

    let mut recording = Recording::new()?;
    let mut session = world.record(&mut recording)?;
    let w = session.world();
    assert_eq!(
        w.cast_ray([-2.0, 0.0, 0.0], [4.0, 0.0, 0.0], QueryFilter::new().id(11))?
            .len(),
        1
    );
    w.step(1.0 / 60.0, 4)?.into_result()?;
    // Trailing query after the final Step with no following Step before EOF.
    assert_eq!(
        w.cast_ray([0.0, -2.0, 0.0], [0.0, 4.0, 0.0], QueryFilter::new().id(22))?
            .len(),
        1
    );
    session.finish()?;
    drop(world);

    let mut player = f.create_replay_player(&recording, 1)?;
    assert!(player.step_frame()?);
    assert_eq!(player.frame()?, 1);
    assert_eq!(player.frame_query_count()?, 1);
    let committed = player.frame_query(0)?;
    let committed_hit = player.frame_query_hit(0, 0)?;
    assert_eq!(committed.query_type, RecQueryType::CastRay);
    assert_eq!(committed.id, 11);

    // Stepping into EOF must not clobber the last committed frame's queries or hits.
    assert!(!player.step_frame()?);
    assert!(player.is_at_end()?);
    assert_eq!(player.frame()?, 1);
    assert_eq!(player.frame_query_count()?, 1);
    assert_eq!(player.frame_query(0)?.id, 11);
    assert_eq!(player.frame_query_hit(0, 0)?, committed_hit);

    // Seeking the current frame and restarting via sub_step_frame must match identically.
    player.seek_frame(1)?;
    assert_eq!(player.frame_query_count()?, 1);
    assert_eq!(player.frame_query(0)?.id, 11);
    let sought_hit = player.frame_query_hit(0, 0)?;
    assert_eq!(
        (sought_hit.point, sought_hit.normal, sought_hit.fraction),
        (
            committed_hit.point,
            committed_hit.normal,
            committed_hit.fraction
        )
    );

    player.restart()?;
    player.sub_step_frame()?;
    assert_eq!(player.frame()?, 1);
    assert_eq!(player.frame_query(0)?.id, 11);
    player.sub_step_frame()?;
    assert!(player.is_at_end()?);
    assert_eq!(player.frame_query_count()?, 1);
    assert_eq!(player.frame_query(0)?.id, 11);
    let eof_hit = player.frame_query_hit(0, 0)?;
    assert_eq!(
        (eof_hit.point, eof_hit.normal, eof_hit.fraction),
        (
            committed_hit.point,
            committed_hit.normal,
            committed_hit.fraction
        )
    );
    Ok(())
}

#[test]
fn keyframe_policy_strictly_enforces_small_memory_budget() -> boxddd::Result<()> {
    let _guard = replay_test_lock();
    let recording = record_body_and_ray_per_frame()?;
    let mut player = foundation().create_replay_player(&recording, 1)?;
    player.set_keyframe_policy(1, 1)?;
    while player.step_frame()? {
        assert!(
            player.keyframe_bytes()? <= 1,
            "keyframe_bytes={} exceeded 1-byte budget at frame {}",
            player.keyframe_bytes()?,
            player.frame()?
        );
    }
    assert_eq!(player.frame()?, 4);
    assert_eq!(player.keyframe_bytes()?, 0);
    // Seeking still works cleanly by replaying from frame 0.
    player.seek_frame(2)?;
    assert_eq!(player.frame()?, 2);
    assert_eq!(player.body_count()?, 2);
    assert_eq!(player.keyframe_bytes()?, 0);
    Ok(())
}
