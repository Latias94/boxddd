use std::path::Path;

#[path = "../build/overlay.rs"]
mod overlay;

fn patch(source: &str) -> Option<String> {
    overlay::patch_c_source(
        Path::new("fixture.c"),
        source,
        &["new\ncontext", "fixed"],
        &[("old\ncontext", "new\ncontext"), ("broken", "fixed")],
    )
}

#[test]
fn lf_and_crlf_produce_the_same_overlay() {
    for source in ["old\ncontext\nbroken\n", "old\r\ncontext\r\nbroken\r\n"] {
        assert_eq!(patch(source).as_deref(), Some("new\ncontext\nfixed\n"));
    }
}

#[test]
fn upstream_fix_keeps_the_original_file() {
    assert_eq!(patch("new\r\ncontext\r\nfixed\r\n"), None);
}

#[test]
#[should_panic(expected = "fixture.c: expected exactly one occurrence of \"broken\", found 0")]
fn missing_needle_fails_the_build() {
    patch("old\ncontext\nchanged\n");
}

#[test]
#[should_panic(expected = "fixture.c: expected exactly one occurrence of \"broken\", found 2")]
fn duplicate_needle_fails_the_build() {
    patch("old\ncontext\nbroken\nbroken\n");
}

#[test]
#[should_panic(expected = "found 0")]
fn partial_upstream_fix_is_drift() {
    patch("new\ncontext\nbroken\n");
}

#[test]
fn vendored_overlays_accept_lf_and_crlf() {
    type Prepare = fn(&Path, &str) -> String;
    let cases: [(&str, Prepare); 9] = [
        ("body.c", overlay::prepare_body_c),
        ("height_field.c", overlay::prepare_height_field_c),
        ("joint.c", overlay::prepare_joint_c),
        ("mesh.c", overlay::prepare_mesh_c),
        ("recording.c", overlay::prepare_recording_c),
        ("replay.c", overlay::prepare_replay_c),
        ("sensor.c", overlay::prepare_sensor_c),
        ("solver.c", overlay::prepare_solver_c),
        ("timer.c", overlay::prepare_timer_c),
    ];
    for (name, prepare) in cases {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("third-party/box3d/src")
            .join(name);
        let source = std::fs::read_to_string(&path)
            .unwrap()
            .replace("\r\n", "\n");
        let patched = prepare(&path, &source);
        assert_ne!(patched, source);
        assert_eq!(prepare(&path, &source.replace('\n', "\r\n")), patched);
    }
}

#[test]
fn replay_clears_fresh_scratch_and_only_the_slots_being_decoded() {
    let source = include_str!("../third-party/box3d/src/replay.c");
    let patched = overlay::prepare_replay_c(Path::new("replay.c"), source);
    assert!(
        patched.find("memset( grown, 0,").unwrap() < patched.find("memcpy( grown, *data,").unwrap()
    );
    assert_eq!(
        patched
            .matches("memset( &rdr->hits[i], 0, sizeof( b3RecRecordedHit ) );\n\t\trdr->hits[i].id")
            .count(),
        5
    );
    assert!(patched.contains("memset( &rdr->hits[total + i], 0, sizeof( b3RecRecordedHit ) );\n\t\t\trdr->hits[total + i].plane"));
}

#[test]
#[should_panic(expected = "unexpected query dispatchers")]
fn replay_detects_a_changed_hit_decoder() {
    let source = include_str!("../third-party/box3d/src/replay.c");
    overlay::prepare_replay_c(
        Path::new("replay.c"),
        &source.replacen("rdr->hits[i].id", "other.id", 1),
    );
}
