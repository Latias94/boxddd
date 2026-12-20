use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::mem::{align_of, offset_of, size_of};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;

use boxddd_sys::ffi;

/// Serialize raw FFI world create/destroy tests within this binary so `cargo test`
/// (which runs tests on multiple threads inside one process) never races Box3D's
/// unlocked global world slot table.
static WORLD_LOCK: Mutex<()> = Mutex::new(());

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

unsafe fn create_world(def: &ffi::b3WorldDef) -> ffi::b3WorldId {
    #[cfg(feature = "double-precision")]
    unsafe {
        ffi::b3CreateWorldDoublePrecision(def)
    }
    #[cfg(not(feature = "double-precision"))]
    unsafe {
        ffi::b3CreateWorld(def)
    }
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
