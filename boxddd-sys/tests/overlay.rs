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
