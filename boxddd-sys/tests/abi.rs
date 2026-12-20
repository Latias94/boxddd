use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::mem::{align_of, offset_of, size_of};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;

use boxddd_sys::{create_world, ffi};

/// Serialize raw FFI world create/destroy tests within this binary so `cargo test`
/// (which runs tests on multiple threads inside one process) never races Box3D's
/// unlocked global world slot table.
static WORLD_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn native_abi_matches_bindings_and_recording_format() {
    let abi = boxddd_sys::native_abi();
    assert_eq!(
        abi.compiled_double_precision,
        u8::from(boxddd_sys::COMPILED_DOUBLE_PRECISION)
    );
    assert_eq!(
        abi.compiled_validation,
        u8::from(boxddd_sys::COMPILED_VALIDATION_ENABLED)
    );
    assert_eq!(abi.max_manifold_points, ffi::B3_MAX_MANIFOLD_POINTS);
    assert_eq!(ffi::B3_MAX_MANIFOLDS, 8);
    assert_eq!(ffi::B3_MAX_WORKERS, 32);
    assert_eq!(ffi::B3_MAX_WORLDS, 128);
    assert_eq!(abi.min_scale, ffi::B3_MIN_SCALE as f32);
    assert_eq!(abi.max_shapes, ffi::B3_MAX_SHAPES);
    assert_eq!(
        abi.qh_vertex_size,
        if size_of::<usize>() == 8 { 48 } else { 32 }
    );
    assert_eq!(abi.compound_header_size, size_of::<ffi::b3CompoundData>());
    assert_eq!(abi.compound_node_size, size_of::<ffi::b3TreeNode>());
    assert_eq!(
        abi.compound_child_size,
        size_of::<ffi::b3Transform>() + size_of::<ffi::b3Vec3>() + 3 * size_of::<u32>()
    );
    for units in [1.0, 2.5, 100.0] {
        assert_eq!(abi.linear_slop(units), 0.005 * units);
        assert_eq!(
            abi.speculative_distance(units),
            4.0 * abi.linear_slop(units)
        );
        assert_eq!(abi.aabb_margin(units), 0.05 * units);
        assert_eq!(
            abi.huge(units),
            if boxddd_sys::COMPILED_DOUBLE_PRECISION {
                1e9
            } else {
                1e5
            } * units
        );
    }
    assert_eq!(abi.aabb_size, size_of::<ffi::b3AABB>());
    assert_eq!(abi.tree_node_size, size_of::<ffi::b3TreeNode>());
    assert_eq!(abi.mesh_header_size, size_of::<ffi::b3MeshData>());
    assert_eq!(abi.mesh_node_size, size_of::<ffi::b3MeshNode>());
    assert_eq!(
        abi.height_field_header_size,
        size_of::<ffi::b3HeightFieldData>()
    );
    assert_eq!(abi.tree_stack_size, 512);
    assert_eq!(abi.recording_header_size, 48);
    assert_eq!(abi.recording_length_scale_offset, 12);
    assert_eq!(abi.rec_magic, u32::from_le_bytes(*b"B3RC"));
    assert_eq!(abi.rec_version_major, 9);
    assert_eq!(abi.rec_op_step, 0x80);
    assert_eq!(abi.rec_op_destroy_world, 0x01);
    assert_eq!(size_of::<ffi::b3WorldId>(), 4);
    assert!(abi.body_size > 0 && abi.body_sim_size > 0 && abi.body_state_size > 0);
    assert!(
        abi.shape_size > 0 && abi.contact_size > 0 && abi.island_size > 0 && abi.set_item_size > 0
    );
}

#[cfg(any(force_bindgen, not(has_pregenerated)))]
const BINDINGS: &str = include_str!(concat!(env!("OUT_DIR"), "/bindings.rs"));
#[cfg(all(has_pregenerated, not(force_bindgen), feature = "double-precision"))]
const BINDINGS: &str = include_str!("../src/bindings_pregenerated_double.rs");
#[cfg(all(
    has_pregenerated,
    not(force_bindgen),
    not(feature = "double-precision")
))]
const BINDINGS: &str = include_str!("../src/bindings_pregenerated.rs");

#[test]
fn bindings_omit_unavailable_functions() {
    assert!(!BINDINGS.contains("pub fn b3World_DumpShapeBounds"));
    assert!(!BINDINGS.contains("pub fn b3InternalAssert"));
}

#[cfg(all(
    feature = "build-from-source",
    any(target_os = "macos", target_os = "linux")
))]
#[test]
fn native_archive_defines_every_bound_function() {
    if env!("BOXDDD_SYS_HOST") != env!("BOXDDD_SYS_TARGET") {
        return;
    }
    let archive = PathBuf::from(env!("OUT_DIR")).join("libbox3d.a");
    let output = match Command::new("nm").arg("-g").arg(archive).output() {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return,
        result => result.unwrap(),
    };
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let symbols = String::from_utf8_lossy(&output.stdout);
    let defined: std::collections::HashSet<_> = symbols
        .lines()
        .filter_map(|line| line.split_once(" T "))
        .map(|(_, name)| name.trim().trim_start_matches('_'))
        .collect();
    let mut functions = BINDINGS
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("pub fn "))
        .filter_map(|decl| decl.split_once('('))
        .map(|(name, _)| name)
        .filter(|name| name.starts_with("b3"))
        .peekable();
    assert!(functions.peek().is_some());
    let missing: Vec<_> = functions.filter(|name| !defined.contains(name)).collect();
    assert!(
        missing.is_empty(),
        "unresolved Box3D functions: {missing:?}"
    );
}

#[test]
fn runtime_abi_and_world_smoke() {
    let _guard = WORLD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let version = unsafe { ffi::b3GetVersion() };
    assert!(version.major >= 0);

    let linked_double = unsafe { ffi::b3IsDoublePrecision() };
    assert_eq!(linked_double, boxddd_sys::COMPILED_DOUBLE_PRECISION);

    let max_manifold_points = unsafe { ffi::b3GetMaxManifoldPoints() };
    assert_eq!(max_manifold_points, ffi::B3_MAX_MANIFOLD_POINTS as i32);

    let def = unsafe { ffi::b3DefaultWorldDef() };
    let world = unsafe { create_world(&def) };
    assert!(unsafe { ffi::b3World_IsValid(world) });

    // Pull-model step smoke: BeginStep -> ContinueStep loop completes cleanly.
    // Execute each task in `tasks` once; `joinTasks` names earlier deferred tasks to wait for
    // (already complete on a synchronous driver) and must never be re-executed.
    let mut batch = unsafe { ffi::b3World_BeginStep(world, 1.0 / 60.0, 4) };
    while batch.count > 0 || batch.joinCount > 0 {
        for i in 0..batch.count {
            let task = unsafe { *batch.tasks.add(i as usize) };
            if let Some(fcn) = task.fcn {
                unsafe { fcn(task.context) };
            }
        }
        batch = unsafe { ffi::b3World_ContinueStep(world) };
    }

    unsafe { ffi::b3DestroyWorld(world) };
    assert!(!unsafe { ffi::b3World_IsValid(world) });
}

#[test]
fn far_field_sensor_distinguishes_overlap_from_intersecting_bounds() {
    let _guard = WORLD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let origin = if boxddd_sys::COMPILED_DOUBLE_PRECISION {
        1.0e8
    } else {
        1.0e4
    };
    let sphere = ffi::b3Sphere {
        center: ffi::b3Vec3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        radius: 0.25,
    };
    // Both offsets round away in f32 at 1e8. Keep the AABBs intersecting
    // even after separation so only the narrow phase can end the overlap.
    let inside = pos(origin + 0.375, origin, origin);
    let outside = pos(origin + 0.375, origin + 0.375, origin);
    unsafe {
        let world = create_world(&ffi::b3DefaultWorldDef());
        let mut body = ffi::b3DefaultBodyDef();
        body.position = pos(origin, origin, origin);
        let sensor = ffi::b3CreateBody(world, &body);
        let mut shape = ffi::b3DefaultShapeDef();
        shape.isSensor = true;
        shape.enableSensorEvents = true;
        let sensor_id = ffi::b3CreateSphereShape(sensor, &shape, &sphere);

        body.type_ = ffi::b3BodyType_b3_kinematicBody;
        body.position = inside;
        let visitor = ffi::b3CreateBody(world, &body);
        shape.isSensor = false;
        let visitor_id = ffi::b3CreateSphereShape(visitor, &shape, &sphere);

        ffi::b3World_Step(world, 1.0 / 60.0, 1);
        let events = ffi::b3World_GetSensorEvents(world);
        assert_eq!((events.beginCount, events.endCount), (1, 0));
        let begin = *events.beginEvents;
        assert_eq!(begin.sensorShapeId.index1, sensor_id.index1);
        assert_eq!(begin.visitorShapeId.index1, visitor_id.index1);

        ffi::b3Body_SetTransform(visitor, outside, body.rotation);
        ffi::b3World_Step(world, 1.0 / 60.0, 1);
        let events = ffi::b3World_GetSensorEvents(world);
        assert_eq!((events.beginCount, events.endCount), (0, 1));
        let end = *events.endEvents;
        assert_eq!(end.sensorShapeId.index1, sensor_id.index1);
        assert_eq!(end.visitorShapeId.index1, visitor_id.index1);
        ffi::b3DestroyWorld(world);
    }
}

#[test]
fn ccd_with_null_pre_solve_callback_does_not_crash() {
    let _guard = WORLD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut def = unsafe { ffi::b3DefaultWorldDef() };
    def.enableContinuous = true;
    let world = unsafe { create_world(&def) };

    let mut ground_def = unsafe { ffi::b3DefaultBodyDef() };
    ground_def.type_ = ffi::b3BodyType_b3_staticBody;
    let ground = unsafe { ffi::b3CreateBody(world, &ground_def) };
    let mut ground_shape = unsafe { ffi::b3DefaultShapeDef() };
    ground_shape.enablePreSolveEvents = true;
    let floor_box = unsafe { ffi::b3MakeBoxHull(20.0, 1.0, 20.0) };
    unsafe { ffi::b3CreateHullShape(ground, &ground_shape, &floor_box.base) };

    let mut bullet_def = unsafe { ffi::b3DefaultBodyDef() };
    bullet_def.type_ = ffi::b3BodyType_b3_dynamicBody;
    bullet_def.isBullet = true;
    bullet_def.position = pos(0.0, 10.0, 0.0);
    bullet_def.linearVelocity = ffi::b3Vec3 {
        x: 0.0,
        y: -200.0,
        z: 0.0,
    };
    let bullet = unsafe { ffi::b3CreateBody(world, &bullet_def) };
    let mut bullet_shape = unsafe { ffi::b3DefaultShapeDef() };
    bullet_shape.enablePreSolveEvents = true;
    let sphere = ffi::b3Sphere {
        center: ffi::b3Vec3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        radius: 0.5,
    };
    unsafe { ffi::b3CreateSphereShape(bullet, &bullet_shape, &sphere) };

    // Explicitly leave preSolveFcn NULL and step so CCD triggers.
    unsafe { ffi::b3World_SetPreSolveCallback(world, None, std::ptr::null_mut()) };
    for _ in 0..5 {
        unsafe { ffi::b3World_Step(world, 1.0 / 60.0, 4) };
    }

    unsafe { ffi::b3DestroyWorld(world) };
}

#[test]
fn c_compiler_layout_and_bitfield_probe_matches_rust_ffi() {
    // Only execute the native C probe when host == target and C builds are enabled.
    if env!("BOXDDD_SYS_HOST") != env!("BOXDDD_SYS_TARGET") {
        return;
    }

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let include_dir = manifest_dir.join("third-party/box3d/include");

    let c_probe = r#"
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "box3d/box3d.h"

#define EMIT_TYPE(T) \
    printf("type:%s:%zu:%zu\n", #T, sizeof(T), _Alignof(T))
#define EMIT_OFF(T, F) \
    printf("off:%s.%s:%zu\n", #T, #F, offsetof(T, F))

int main(void) {
    EMIT_TYPE(b3Vec2);
    EMIT_TYPE(b3Vec3);
    EMIT_TYPE(b3Quat);
    EMIT_TYPE(b3Pos);
    EMIT_TYPE(b3Transform);
    EMIT_TYPE(b3WorldTransform);
    EMIT_TYPE(b3AABB);
    EMIT_TYPE(b3WorldDef);
    EMIT_TYPE(b3BodyDef);
    EMIT_TYPE(b3ShapeDef);
    EMIT_TYPE(b3SurfaceMaterial);
    EMIT_TYPE(b3HullData);
    EMIT_TYPE(b3BoxHull);
    EMIT_TYPE(b3DebugDraw);
    EMIT_TYPE(b3MeshNode);
    EMIT_TYPE(b3Task);
    EMIT_TYPE(b3TaskBatch);
    EMIT_TYPE(b3MotionLockJointDef);
    EMIT_TYPE(b3MoverJointDef);
    EMIT_TYPE(b3PogoJointDef);
    EMIT_TYPE(b3TireJointDef);

    EMIT_OFF(b3SurfaceMaterial, userMaterialId);
    EMIT_OFF(b3ShapeDef, baseMaterial);
    EMIT_OFF(b3ShapeDef, enableSpeculativeContact);
    EMIT_OFF(b3ShapeDef, internalValue);
    EMIT_OFF(b3DebugDraw, drawingBounds);
    EMIT_OFF(b3DebugDraw, context);
    EMIT_OFF(b3BodyDef, position);
    EMIT_OFF(b3BodyDef, internalValue);
    EMIT_OFF(b3WorldDef, internalValue);
    EMIT_OFF(b3TaskBatch, joinCount);

    /* Bitfield wire check for b3MeshNode: pack known values and dump raw 4-byte words */
    b3MeshNode node;
    memset(&node, 0, sizeof(node));
    node.data.asNode.axis = 2;
    node.data.asNode.childOffset = 0x123456;
    node.triangleOffset = 0x9abcdef0u;
    uint32_t words[sizeof(b3MeshNode) / 4];
    memcpy(words, &node, sizeof(words));
    printf("bitfield:b3MeshNode:%u:%u:%u:%u:%u:%u:%u:%u\n",
        words[0], words[1], words[2], words[3],
        words[4], words[5], words[6], words[7]);
    return 0;
}
"#;

    let unique = format!(
        "boxddd-abi-probe-{}-{}-{}",
        std::process::id(),
        if boxddd_sys::COMPILED_DOUBLE_PRECISION {
            "f64"
        } else {
            "f32"
        },
        if boxddd_sys::COMPILED_VALIDATION_ENABLED {
            "val"
        } else {
            "std"
        }
    );
    let tmp_dir = env::temp_dir().join(unique);
    fs::create_dir_all(&tmp_dir).unwrap();
    let src_path = tmp_dir.join("probe.c");
    let exe_path = tmp_dir.join(if cfg!(windows) { "probe.exe" } else { "probe" });
    fs::write(&src_path, c_probe).unwrap();

    let compiler = cc::Build::new()
        .target(env!("BOXDDD_SYS_TARGET"))
        .host(env!("BOXDDD_SYS_HOST"))
        .opt_level(0)
        .get_compiler();

    // Preserve cc-discovered toolchain env (INCLUDE/LIB/PATH on MSVC) and default args.
    let mut cmd = compiler.to_command();
    if compiler.is_like_msvc() {
        cmd.arg("/nologo")
            .arg("/std:c17")
            .arg(format!("/I{}", include_dir.display()))
            .arg(format!("/Fe:{}", exe_path.display()))
            .arg(format!("/Fo:{}\\", tmp_dir.display()));
        if boxddd_sys::COMPILED_DOUBLE_PRECISION {
            cmd.arg("/DBOX3D_DOUBLE_PRECISION");
        }
        cmd.arg(&src_path);
    } else {
        cmd.arg("-std=c17")
            .arg(format!("-I{}", include_dir.display()))
            .arg("-o")
            .arg(&exe_path);
        if boxddd_sys::COMPILED_DOUBLE_PRECISION {
            cmd.arg("-DBOX3D_DOUBLE_PRECISION");
        }
        cmd.arg(&src_path);
    }

    let compile_out = cmd
        .output()
        .expect("failed to invoke C compiler for ABI probe");
    assert!(
        compile_out.status.success(),
        "ABI probe C compilation failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile_out.stdout),
        String::from_utf8_lossy(&compile_out.stderr),
    );

    let run_out = Command::new(&exe_path)
        .output()
        .expect("failed to execute compiled C ABI probe");
    let _ = fs::remove_dir_all(&tmp_dir);
    assert!(
        run_out.status.success(),
        "ABI probe execution failed:\n{}",
        String::from_utf8_lossy(&run_out.stderr),
    );

    let mut types: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut offsets: BTreeMap<String, usize> = BTreeMap::new();
    let mut c_mesh_node_words: Option<[u32; 8]> = None;

    for line in String::from_utf8_lossy(&run_out.stdout).lines() {
        let parts: Vec<&str> = line.split(':').collect();
        match parts.as_slice() {
            ["type", name, sz, al] => {
                types.insert(
                    (*name).to_string(),
                    (sz.parse().unwrap(), al.parse().unwrap()),
                );
            }
            ["off", name, off] => {
                offsets.insert((*name).to_string(), off.parse().unwrap());
            }
            ["bitfield", "b3MeshNode", rest @ ..] if rest.len() == 8 => {
                let mut words = [0u32; 8];
                for (i, w) in rest.iter().enumerate() {
                    words[i] = w.parse().unwrap();
                }
                c_mesh_node_words = Some(words);
            }
            _ => {}
        }
    }

    macro_rules! check_type {
        ($ty:ident) => {
            let expected = types
                .get(stringify!($ty))
                .unwrap_or_else(|| panic!("missing C probe entry for {}", stringify!($ty)));
            assert_eq!(
                (size_of::<ffi::$ty>(), align_of::<ffi::$ty>()),
                *expected,
                "size/align mismatch for {}",
                stringify!($ty)
            );
        };
    }

    macro_rules! check_off {
        ($ty:ident, $field:ident) => {
            let key = concat!(stringify!($ty), ".", stringify!($field));
            let expected = offsets
                .get(key)
                .unwrap_or_else(|| panic!("missing C probe offset for {key}"));
            assert_eq!(
                offset_of!(ffi::$ty, $field),
                *expected,
                "offset mismatch for {key}"
            );
        };
    }

    check_type!(b3Vec2);
    check_type!(b3Vec3);
    check_type!(b3Quat);
    check_type!(b3Pos);
    check_type!(b3Transform);
    check_type!(b3WorldTransform);
    check_type!(b3AABB);
    check_type!(b3WorldDef);
    check_type!(b3BodyDef);
    check_type!(b3ShapeDef);
    check_type!(b3SurfaceMaterial);
    check_type!(b3HullData);
    check_type!(b3BoxHull);
    check_type!(b3DebugDraw);
    check_type!(b3MeshNode);
    check_type!(b3Task);
    check_type!(b3TaskBatch);
    check_type!(b3MotionLockJointDef);
    check_type!(b3MoverJointDef);
    check_type!(b3PogoJointDef);
    check_type!(b3TireJointDef);

    check_off!(b3SurfaceMaterial, userMaterialId);
    check_off!(b3ShapeDef, baseMaterial);
    check_off!(b3ShapeDef, enableSpeculativeContact);
    check_off!(b3ShapeDef, internalValue);
    check_off!(b3DebugDraw, drawingBounds);
    check_off!(b3DebugDraw, context);
    check_off!(b3BodyDef, position);
    check_off!(b3BodyDef, internalValue);
    check_off!(b3WorldDef, internalValue);
    check_off!(b3TaskBatch, joinCount);

    // Verify b3MeshNode bitfield layout round-trips identically with C.
    let c_words = c_mesh_node_words.expect("missing C bitfield probe for b3MeshNode");
    let mut r_node: ffi::b3MeshNode = unsafe { std::mem::zeroed() };
    unsafe {
        r_node.data.asNode.set_axis(2);
        r_node.data.asNode.set_childOffset(0x123456);
    }
    r_node.triangleOffset = 0x9abcdef0;
    let r_words: [u32; 8] = unsafe { std::mem::transmute(r_node) };
    assert_eq!(
        r_words, c_words,
        "b3MeshNode bitfield representation diverged from C compiler"
    );
}

fn pos(x: f64, y: f64, z: f64) -> ffi::b3Pos {
    #[cfg(feature = "double-precision")]
    {
        ffi::b3Pos { x, y, z }
    }
    #[cfg(not(feature = "double-precision"))]
    {
        ffi::b3Pos {
            x: x as f32,
            y: y as f32,
            z: z as f32,
        }
    }
}

#[cfg(feature = "build-from-source")]
fn vec3(x: f32, y: f32, z: f32) -> ffi::b3Vec3 {
    ffi::b3Vec3 { x, y, z }
}

#[test]
fn abi_is_independent_of_process_length_scale() {
    let _guard = WORLD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let before = boxddd_sys::native_abi();
    unsafe {
        let saved = ffi::b3GetLengthUnitsPerMeter();
        ffi::b3SetLengthUnitsPerMeter(7.5);
        let during = boxddd_sys::native_abi();
        ffi::b3SetLengthUnitsPerMeter(saved);
        assert_eq!(before, during);
    }
}

#[cfg(feature = "build-from-source")]
#[test]
fn tiny_height_field_clips_far_overlaps_queries_and_casts() {
    unsafe extern "C" fn count_triangle(
        _: ffi::b3Vec3,
        _: ffi::b3Vec3,
        _: ffi::b3Vec3,
        _: i32,
        context: *mut std::ffi::c_void,
    ) -> bool {
        unsafe { *context.cast::<i32>() += 1 };
        true
    }
    let _guard = WORLD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let field = ffi::b3CreateGrid(2, 2, vec3(1e-20, 1.0, 1.0), false);
        assert!(!field.is_null());
        let world = create_world(&ffi::b3DefaultWorldDef());
        let body = ffi::b3CreateBody(world, &ffi::b3DefaultBodyDef());
        let shape = ffi::b3CreateHeightFieldShape(body, &ffi::b3DefaultShapeDef(), field);
        assert!(ffi::b3Shape_IsValid(shape));
        let transform = ffi::b3Body_GetTransform(body);
        let point = vec3(0.0, 0.0, 0.0);
        let proxy = ffi::b3ShapeProxy {
            points: &point,
            count: 1,
            radius: 0.25,
        };
        for x in [-1000.0, 1000.0] {
            let relative = ffi::b3Transform {
                p: vec3(-x, 0.0, -0.5),
                q: transform.q,
            };
            assert!(!ffi::b3OverlapHeightField(field, relative, &proxy));
            assert!(!ffi::b3Body_OverlapShape(
                body,
                pos(x.into(), 0.0, 0.5),
                &proxy,
                ffi::b3DefaultQueryFilter(),
                transform
            ));
        }
        let mut hits = 0i32;
        let bounds = ffi::b3AABB {
            lowerBound: vec3(-1000.0, -1.0, -1.0),
            upperBound: vec3(1000.0, 1.0, 2.0),
        };
        ffi::b3QueryHeightField(field, bounds, Some(count_triangle), (&raw mut hits).cast());
        assert_eq!(hits, 2);
        // Inside the broad-phase margin, but far outside the only column.
        let ray = ffi::b3RayCastInput {
            origin: vec3(0.01, 1.0, 0.5),
            translation: vec3(0.0, -2.0, 0.0),
            maxFraction: 1.0,
        };
        assert!(!ffi::b3RayCastHeightField(field, &ray).hit);
        // Both corners of this sweep start more than INT_MAX cells off-grid.
        let origin = vec3(-1.0, 0.28, 0.5);
        let cast = ffi::b3ShapeCastInput {
            proxy: ffi::b3ShapeProxy {
                points: &origin,
                ..proxy
            },
            translation: vec3(2.0, 0.0, 0.0),
            maxFraction: 1.0,
            canEncroach: false,
        };
        assert!(!ffi::b3ShapeCastHeightField(field, &cast).hit);
        ffi::b3DestroyWorld(world);
        ffi::b3DestroyHeightField(field);
    }
}

#[cfg(feature = "build-from-source")]
#[test]
fn vertex_ring_rejects_65536_cliffs_and_releases_all_allocations() {
    const COUNT: i32 = 32_768;
    let mut vertices = vec![vec3(0.0, 0.0, 0.0)];
    let mut indices = Vec::with_capacity(3 * COUNT as usize);
    // Separate outer vertices keep both radial edges of every triangle on the boundary.
    for i in 0..COUNT {
        for j in [2 * i, 2 * i + 1] {
            let angle = std::f32::consts::PI * j as f32 / COUNT as f32;
            vertices.push(vec3(100.0 * angle.cos(), 0.0, 100.0 * angle.sin()));
        }
        indices.extend([0, 2 * i + 2, 2 * i + 1]);
    }
    let _guard = WORLD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let initial = ffi::b3GetByteCount();
        let mut def = ffi::b3MeshDef {
            vertices: vertices.as_mut_ptr(),
            vertexCount: vertices.len() as i32,
            stride: 0,
            indices: indices.as_mut_ptr(),
            triangleCount: COUNT - 1,
            materialIndices: std::ptr::null_mut(),
            weldTolerance: 0.0,
            weldVertices: false,
            useMedianSplit: true,
            identifyEdges: true,
            clockWiseWinding: false,
        };
        let valid = ffi::b3CreateMesh(&def, std::ptr::null_mut(), 0);
        assert!(!valid.is_null());
        ffi::b3DestroyMesh(valid);
        def.triangleCount = COUNT;
        assert!(ffi::b3CreateMesh(&def, std::ptr::null_mut(), 0).is_null());
        assert_eq!(ffi::b3GetByteCount(), initial);
    }
}

#[cfg(feature = "build-from-source")]
#[test]
fn replay_overlap_does_not_inherit_the_previous_cast_hit() {
    unsafe extern "C" fn overlap(_: ffi::b3ShapeId, _: *mut std::ffi::c_void) -> bool {
        true
    }
    unsafe extern "C" fn cast(
        _: ffi::b3ShapeId,
        _: ffi::b3Pos,
        _: ffi::b3Vec3,
        _: f32,
        _: u64,
        _: i32,
        _: i32,
        _: *mut std::ffi::c_void,
    ) -> f32 {
        1.0
    }
    let _guard = WORLD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let world = create_world(&ffi::b3DefaultWorldDef());
        let body = ffi::b3CreateBody(world, &ffi::b3DefaultBodyDef());
        let sphere = ffi::b3Sphere {
            center: vec3(0.0, 0.0, 0.0),
            radius: 1.0,
        };
        ffi::b3CreateSphereShape(body, &ffi::b3DefaultShapeDef(), &sphere);
        let rec = ffi::b3CreateRecording(16);
        ffi::b3World_StartRecording(world, rec);
        let filter = ffi::b3DefaultQueryFilter();
        ffi::b3World_CastRay(
            world,
            pos(-3.0, 0.0, 0.0),
            vec3(6.0, 0.0, 0.0),
            filter,
            Some(cast),
            std::ptr::null_mut(),
        );
        let bounds = ffi::b3AABB {
            lowerBound: vec3(-2.0, -2.0, -2.0),
            upperBound: vec3(2.0, 2.0, 2.0),
        };
        ffi::b3World_OverlapAABB(world, bounds, filter, Some(overlap), std::ptr::null_mut());
        ffi::b3World_Step(world, 1.0 / 60.0, 1);
        ffi::b3World_StopRecording(world);
        ffi::b3DestroyWorld(world);
        let player = ffi::b3CreatePlayer(
            ffi::b3Recording_GetData(rec).cast(),
            ffi::b3Recording_GetSize(rec),
            1,
        );
        ffi::b3DestroyRecording(rec);
        assert!(!player.is_null());
        assert!(ffi::b3RecPlayer_StepFrame(player));
        assert!(!ffi::b3RecPlayer_HasDiverged(player));
        assert_eq!(ffi::b3RecPlayer_GetFrameQueryCount(player), 2);
        for i in 0..2 {
            assert_eq!(ffi::b3RecPlayer_GetFrameQuery(player, i).hitCount, 1);
        }
        let ray = ffi::b3RecPlayer_GetFrameQueryHit(player, 0, 0);
        let hit = ffi::b3RecPlayer_GetFrameQueryHit(player, 1, 0);
        ffi::b3DestroyPlayer(player);
        assert!(ray.fraction > 0.0 && ray.point.x != 0.0 && ray.normal.x != 0.0);
        assert_eq!(hit.shape.index1, ray.shape.index1);
        assert_eq!([hit.point.x, hit.point.y, hit.point.z], [0.0; 3]);
        assert_eq!(
            [hit.normal.x, hit.normal.y, hit.normal.z, hit.fraction],
            [0.0; 4]
        );
    }
}

#[cfg(feature = "build-from-source")]
mod recording_limits {
    use super::*;

    // Private recording.h layout. b3Recording starts with this buffer.
    #[repr(C)]
    struct Buffer {
        data: *mut u8,
        capacity: i32,
        size: i32,
        count_only: bool,
    }

    unsafe extern "C" {
        fn b3RecBufAppend(buf: *mut Buffer, data: *const u8, size: i32);
        fn b3RecPatchU32(buf: *mut Buffer, offset: i32, value: u32);
        fn b3RecCommitRecord(rec: *mut ffi::b3Recording, opcode: u8, payload: *const u8, size: i32);
        fn b3RecBeginRecord(rec: *mut ffi::b3Recording, opcode: u8);
        fn b3RecEndRecord(rec: *mut ffi::b3Recording);
    }

    #[test]
    fn append_latches_overflow_in_both_modes_and_rejects_invalid_patches() {
        let mut bytes = [1; 4];
        let mut buf = Buffer {
            data: bytes.as_mut_ptr(),
            capacity: 4,
            size: 4,
            count_only: false,
        };
        unsafe {
            for offset in [-1, 1, i32::MAX] {
                b3RecPatchU32(&mut buf, offset, 0);
            }
            for count_only in [true, false] {
                buf.count_only = count_only;
                buf.size = i32::MAX;
                b3RecBufAppend(&mut buf, &2, 1);
                assert_eq!(buf.size, -1);
                b3RecPatchU32(&mut buf, 0, 0);
                b3RecBufAppend(&mut buf, &2, 1);
                assert_eq!(buf.size, -1);
            }
        }
        assert_eq!(bytes, [1; 4]);
    }

    #[test]
    fn oversized_payload_latches_through_stop_and_recording_can_be_reused() {
        let _guard = WORLD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let payload = vec![0; 1 << 24];
        unsafe {
            let world = create_world(&ffi::b3DefaultWorldDef());
            let rec = ffi::b3CreateRecording(16);
            for buffered in [true, false] {
                ffi::b3World_StartRecording(world, rec);
                assert!(ffi::b3Recording_GetSize(rec) > 0);
                if buffered {
                    b3RecCommitRecord(rec, 0, payload.as_ptr(), payload.len() as i32);
                } else {
                    b3RecBeginRecord(rec, 0);
                    b3RecBufAppend(rec.cast(), payload.as_ptr(), payload.len() as i32);
                    b3RecEndRecord(rec);
                }
                assert_eq!(ffi::b3Recording_GetSize(rec), -1);
                ffi::b3World_StopRecording(world);
                assert_eq!(ffi::b3Recording_GetSize(rec), -1);
            }
            ffi::b3DestroyRecording(rec);
            ffi::b3DestroyWorld(world);
        }
    }
}
