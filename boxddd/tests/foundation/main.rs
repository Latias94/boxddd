use boxddd::error::InvalidValueReason;
use boxddd::{
    BoxHull, Compound, DynamicTree, Error, Foundation, FoundationActivity, FoundationConfig,
    HeightField, Hull, MeshData, Recording, Sphere, SurfaceMaterial, Transform, Vec3,
    allocated_byte_count, compute_sphere_aabb, version,
};
use boxddd_sys::ffi;
use std::process::Command;
use std::sync::{Arc, Barrier};

const CASE_ENV: &str = "BOXDDD_FOUNDATION_TEST_CASE";

fn record_one_frame(foundation: &'static Foundation) -> Recording {
    let mut world = foundation.create_world(foundation.world_def()).unwrap();
    let mut recording = Recording::new().unwrap();
    let mut session = world.record(&mut recording).unwrap();
    session
        .world()
        .step(1.0 / 60.0, 1)
        .unwrap()
        .into_result()
        .unwrap();
    session.finish().unwrap();
    drop(world);
    recording
}

fn run_case(case: &str) {
    let status = Command::new(std::env::current_exe().expect("current test executable"))
        .args(["--exact", "foundation_subprocess_case", "--nocapture"])
        .env(CASE_ENV, case)
        .status()
        .expect("foundation subprocess should start");
    assert!(status.success(), "foundation subprocess case {case} failed");
}

#[test]
fn foundation_process_contract() {
    for case in [
        "tls_world_exit",
        "uninitialized",
        "custom_config",
        "invalid_config",
        "concurrent_same_config",
        "concurrent_conflicting_config",
        "owner_leases",
        "replay_exclusive",
        "replay_failure_restores",
    ] {
        run_case(case);
    }
}

#[test]
fn foundation_subprocess_case() {
    let Ok(case) = std::env::var(CASE_ENV) else {
        return;
    };

    match case.as_str() {
        "tls_world_exit" => {
            let foundation = Foundation::initialize_default().unwrap();
            std::thread::spawn(move || {
                thread_local! {
                    static OWNER: std::cell::RefCell<Option<boxddd::World>> = const { std::cell::RefCell::new(None) };
                }
                // Register the user destructor before World initializes its owner frames.
                OWNER.with(|owner| {
                    let mut world = foundation.create_world(foundation.world_def()).unwrap();
                    world.step(0.01, 1).unwrap().into_result().unwrap();
                    owner.replace(Some(world));
                });
            }).join().unwrap();
            assert_eq!(foundation.activity(), FoundationActivity::default());
        }
        "uninitialized" => {
            let native_length_before = unsafe { ffi::b3GetLengthUnitsPerMeter() };

            assert_eq!(
                Foundation::get().unwrap_err(),
                Error::FoundationUninitialized
            );
            assert_eq!(
                allocated_byte_count().unwrap_err(),
                Error::FoundationUninitialized
            );
            assert_eq!(version().unwrap_err(), Error::FoundationUninitialized);
            assert_eq!(
                compute_sphere_aabb(&Sphere::new(Vec3::ZERO, 1.0), Transform::IDENTITY)
                    .unwrap_err(),
                Error::FoundationUninitialized
            );
            assert_eq!(
                BoxHull::cube(1.0).unwrap_err(),
                Error::FoundationUninitialized
            );
            assert_eq!(
                DynamicTree::new().err().unwrap(),
                Error::FoundationUninitialized
            );
            assert_eq!(
                Recording::new().unwrap_err(),
                Error::FoundationUninitialized
            );
            assert_eq!(
                unsafe { ffi::b3GetLengthUnitsPerMeter() }.to_bits(),
                native_length_before.to_bits()
            );
        }
        "custom_config" => {
            let config = FoundationConfig {
                length_units_per_meter: 100.0,
            };
            let foundation = Foundation::initialize(config).unwrap();
            let same = Foundation::initialize(config).unwrap();
            assert!(std::ptr::eq(foundation, same));
            assert_eq!(foundation.config(), config);
            assert_eq!(
                unsafe { ffi::b3GetLengthUnitsPerMeter() }.to_bits(),
                config.length_units_per_meter.to_bits()
            );

            let world_def = foundation.world_def();
            assert_eq!(world_def.restitution_threshold, 100.0);
            assert_eq!(world_def.hit_event_threshold, 100.0);
            assert_eq!(world_def.contact_speed, 300.0);
            assert_eq!(world_def.maximum_linear_speed, 40_000.0);
            assert_eq!(foundation.body_def().sleep_threshold, 5.0);
            assert!((foundation.shape_def().density - 0.001).abs() < 1.0e-9);

            let mut world = foundation
                .create_world(foundation.world_def_builder().gravity(Vec3::ZERO).build())
                .unwrap();
            assert_eq!(foundation.activity().ordinary_owners, 1);
            let a = world.create_body(foundation.body_def()).unwrap();
            let b = world.create_body(foundation.body_def()).unwrap();
            let tire = boxddd::TireJointDef::new(a, b);
            assert_eq!(tire.radius, 50.0);
            assert_eq!(tire.max_suspension_length, 10.0);
            assert_eq!(tire.rest_length, 10.0);
            world.step(1.0 / 60.0, 1).unwrap().into_result().unwrap();
            drop(world);
            assert_eq!(foundation.activity().ordinary_owners, 0);

            assert_eq!(
                Foundation::initialize(FoundationConfig::default()).unwrap_err(),
                Error::FoundationConflict
            );
            assert_eq!(foundation.config(), config);
            assert_eq!(
                unsafe { ffi::b3GetLengthUnitsPerMeter() }.to_bits(),
                config.length_units_per_meter.to_bits()
            );
        }
        "invalid_config" => {
            for (config, context, reason) in [
                (
                    FoundationConfig {
                        length_units_per_meter: 0.0,
                    },
                    "foundation.length_units_per_meter",
                    InvalidValueReason::OutOfRange,
                ),
                (
                    FoundationConfig {
                        length_units_per_meter: f32::NAN,
                    },
                    "foundation.length_units_per_meter",
                    InvalidValueReason::NonFinite,
                ),
                (
                    FoundationConfig {
                        length_units_per_meter: -1.0,
                    },
                    "foundation.length_units_per_meter",
                    InvalidValueReason::OutOfRange,
                ),
                (
                    FoundationConfig {
                        length_units_per_meter: f32::MIN_POSITIVE,
                    },
                    "foundation.length_units_per_meter",
                    InvalidValueReason::OutOfRange,
                ),
                (
                    FoundationConfig {
                        length_units_per_meter: f32::MAX,
                    },
                    "foundation.length_units_per_meter",
                    InvalidValueReason::OutOfRange,
                ),
            ] {
                assert_eq!(
                    Foundation::initialize(config).unwrap_err(),
                    Error::InvalidValue { context, reason }
                );
                assert_eq!(
                    Foundation::get().unwrap_err(),
                    Error::FoundationUninitialized
                );
            }

            let foundation = Foundation::initialize_default().unwrap();
            assert_eq!(
                foundation.config(),
                FoundationConfig {
                    length_units_per_meter: 1.0,
                }
            );
        }
        "concurrent_same_config" => {
            let config = FoundationConfig::default();
            let barrier = Arc::new(Barrier::new(8));
            let threads: Vec<_> = (0..8)
                .map(|_| {
                    let barrier = Arc::clone(&barrier);
                    std::thread::spawn(move || {
                        barrier.wait();
                        Foundation::initialize(config)
                            .map(|foundation| foundation as *const _ as usize)
                    })
                })
                .collect();
            let addresses: Vec<_> = threads
                .into_iter()
                .map(|thread| thread.join().unwrap().unwrap())
                .collect();
            assert!(addresses.windows(2).all(|pair| pair[0] == pair[1]));
        }
        "concurrent_conflicting_config" => {
            let barrier = Arc::new(Barrier::new(2));
            let configs = [
                FoundationConfig::default(),
                FoundationConfig {
                    length_units_per_meter: 10.0,
                },
            ];
            let threads: Vec<_> = configs
                .into_iter()
                .map(|config| {
                    let barrier = Arc::clone(&barrier);
                    std::thread::spawn(move || {
                        barrier.wait();
                        Foundation::initialize(config).map(|foundation| foundation.config())
                    })
                })
                .collect();
            let results: Vec<_> = threads
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .collect();
            assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
            assert_eq!(
                results
                    .iter()
                    .filter(|result| matches!(result, Err(Error::FoundationConflict)))
                    .count(),
                1
            );
        }
        "owner_leases" => {
            let foundation = Foundation::initialize_default().unwrap();
            let recording = record_one_frame(foundation);
            let replay_bytes = recording.to_vec().unwrap();
            let replay_error = || {
                foundation
                    .create_replay_player(&replay_bytes, 1)
                    .unwrap_err()
            };
            assert_eq!(foundation.activity(), FoundationActivity::default());

            let world = foundation.create_world(foundation.world_def()).unwrap();
            assert_eq!(foundation.activity().ordinary_owners, 1);
            assert_eq!(replay_error(), Error::FoundationBusy);
            drop(world);
            assert_eq!(foundation.activity().ordinary_owners, 0);

            let tree = DynamicTree::new().unwrap();
            assert_eq!(foundation.activity().ordinary_owners, 1);
            assert_eq!(replay_error(), Error::FoundationBusy);
            drop(tree);

            let hull = Hull::rock(1.0).unwrap();
            assert_eq!(foundation.activity().ordinary_owners, 1);
            assert_eq!(replay_error(), Error::FoundationBusy);
            drop(hull);

            let mesh = MeshData::box_mesh(Vec3::ZERO, Vec3::new(1.0, 1.0, 1.0), true).unwrap();
            assert_eq!(foundation.activity().ordinary_owners, 1);
            assert_eq!(replay_error(), Error::FoundationBusy);
            drop(mesh);

            let height_field = HeightField::grid(2, 2, Vec3::new(1.0, 1.0, 1.0), false).unwrap();
            assert_eq!(foundation.activity().ordinary_owners, 1);
            assert_eq!(replay_error(), Error::FoundationBusy);
            drop(height_field);

            let compound =
                Compound::single_sphere(Sphere::new(Vec3::ZERO, 1.0), SurfaceMaterial::default())
                    .unwrap();
            assert_eq!(foundation.activity().ordinary_owners, 1);
            assert_eq!(replay_error(), Error::FoundationBusy);
            assert!(!Compound::validate_bytes(&[]).unwrap());
            drop(compound);

            assert_eq!(foundation.activity(), FoundationActivity::default());
        }
        "replay_exclusive" => {
            let foundation = Foundation::initialize_default().unwrap();
            let recording = record_one_frame(foundation);
            let mut replay_bytes = recording.to_vec().unwrap();
            let offset = boxddd_sys::native_abi().recording_length_scale_offset;
            replay_bytes[offset..offset + 4].copy_from_slice(&2.0_f32.to_le_bytes());
            let detached_storage = Recording::new().unwrap();

            let player = foundation.create_replay_player(&replay_bytes, 1).unwrap();
            assert_eq!(
                foundation.activity(),
                FoundationActivity {
                    ordinary_owners: 0,
                    transient_calls: 0,
                    replay_active: true,
                }
            );
            assert_eq!(
                unsafe { ffi::b3GetLengthUnitsPerMeter() }.to_bits(),
                2.0_f32.to_bits()
            );
            drop(detached_storage);
            assert!(foundation.activity().replay_active);
            assert_eq!(
                foundation.create_world(foundation.world_def()).unwrap_err(),
                Error::FoundationBusy
            );
            assert_eq!(DynamicTree::new().err().unwrap(), Error::FoundationBusy);
            assert_eq!(Hull::rock(1.0).unwrap_err(), Error::FoundationBusy);
            assert_eq!(version().unwrap_err(), Error::FoundationBusy);
            assert_eq!(recording.len().unwrap_err(), Error::FoundationBusy);
            assert_eq!(Recording::new().unwrap_err(), Error::FoundationBusy);
            assert_eq!(
                foundation
                    .create_replay_player(&replay_bytes, 1)
                    .unwrap_err(),
                Error::FoundationBusy
            );
            assert_eq!(
                unsafe { ffi::b3GetLengthUnitsPerMeter() }.to_bits(),
                2.0_f32.to_bits()
            );

            player.close().unwrap();
            assert_eq!(foundation.activity(), FoundationActivity::default());
            assert_eq!(
                unsafe { ffi::b3GetLengthUnitsPerMeter() }.to_bits(),
                foundation.config().length_units_per_meter.to_bits()
            );
            drop(DynamicTree::new().unwrap());

            let player = foundation.create_replay_player(&replay_bytes, 1).unwrap();
            drop(player);
            assert_eq!(foundation.activity(), FoundationActivity::default());
            assert_eq!(
                unsafe { ffi::b3GetLengthUnitsPerMeter() }.to_bits(),
                foundation.config().length_units_per_meter.to_bits()
            );
        }
        "replay_failure_restores" => {
            let header_size = boxddd_sys::native_abi().recording_header_size;

            let foundation = Foundation::initialize(FoundationConfig {
                length_units_per_meter: 100.0,
            })
            .unwrap();
            let recording = record_one_frame(foundation);
            let mut corrupt = recording.to_vec().unwrap();
            let offset = boxddd_sys::native_abi().recording_length_scale_offset;
            corrupt[offset..offset + 4].copy_from_slice(&2.0_f32.to_le_bytes());
            corrupt[header_size..header_size + 16].fill(0);

            assert_eq!(
                foundation.create_replay_player(&corrupt, 1).unwrap_err(),
                Error::NativeFailure
            );
            assert_eq!(foundation.activity(), FoundationActivity::default());
            assert_eq!(
                unsafe { ffi::b3GetLengthUnitsPerMeter() }.to_bits(),
                foundation.config().length_units_per_meter.to_bits()
            );
            assert!(!foundation.validate_replay(&corrupt, 1).unwrap());
            assert_eq!(foundation.activity(), FoundationActivity::default());
            assert_eq!(
                unsafe { ffi::b3GetLengthUnitsPerMeter() }.to_bits(),
                foundation.config().length_units_per_meter.to_bits()
            );
        }
        other => panic!("unknown foundation subprocess case: {other}"),
    }
}

mod foundation_concurrency;

#[test]
fn replay_rejects_bad_step_and_broken_framing() -> boxddd::Result<()> {
    let foundation = Foundation::initialize_default()?;
    let original = record_one_frame(foundation).to_vec()?;
    let abi = boxddd_sys::native_abi();
    let size = abi.recording_header_size;
    let snapshot = u64::from_le_bytes(original[size - 24..size - 16].try_into().unwrap()) as usize;
    let mut step = size + snapshot;
    while original[step] != abi.rec_op_step {
        let [a, b, c] = original[step + 1..step + 4].try_into().unwrap();
        step += 4 + u32::from_le_bytes([a, b, c, 0]) as usize;
    }
    let reject = |bytes: &[u8]| {
        let error = Error::InvalidValue {
            context: "recording.replay_bytes",
            reason: InvalidValueReason::Malformed,
        };
        assert_eq!(
            foundation.create_replay_player(bytes, 1).unwrap_err(),
            error
        );
        assert_eq!(foundation.validate_replay(bytes, 1).unwrap_err(), error);
    };
    let mut bad = original.clone();
    bad[step + 12..step + 16].copy_from_slice(&5000_i32.to_le_bytes());
    reject(&bad);
    bad.clone_from(&original);
    bad[step + 8..step + 12].copy_from_slice(&f32::NAN.to_le_bytes());
    reject(&bad);
    bad.clone_from(&original);
    bad[step + 1..step + 4].fill(0xff);
    reject(&bad);
    reject(&original[..step + 10]);
    // Keep both header bounds valid while cutting off the last payload word.
    bad.clone_from(&original);
    bad[size - 16..size - 8].copy_from_slice(&((step + 10) as u64).to_le_bytes());
    reject(&bad);
    bad.clone_from(&original);
    let end = u64::from_le_bytes(bad[size - 16..size - 8].try_into().unwrap()) as usize;
    assert_eq!(bad[end - 8], abi.rec_op_destroy_world);
    bad[end - 8] ^= 0xff;
    reject(&bad);
    for index in [0, 4, 8, 9, size - 1, size - 9, size - 17] {
        bad.clone_from(&original);
        bad[index] ^= 0xff;
        reject(&bad);
    }
    assert!(matches!(
        Recording::with_capacity(i32::MAX as usize / 2 + 1),
        Err(Error::InvalidValue { .. })
    ));
    Ok(())
}
