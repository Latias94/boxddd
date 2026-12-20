use std::path::Path;

/// Return `None` only for a recognized upstream fix. Check every edit against
/// the original text so one edit cannot hide a missing or duplicate match.
pub fn patch_c_source(
    original: &Path,
    source: &str,
    already_patched: &[&str],
    replacements: &[(&str, &str)],
) -> Option<String> {
    let mut source = source.replace("\r\n", "\n");
    if !already_patched.is_empty() && already_patched.iter().all(|marker| source.contains(marker)) {
        return None;
    }

    let mut edits = Vec::new();
    for &(needle, replacement) in replacements {
        let matches: Vec<_> = source.match_indices(needle).collect();
        let count = matches.len();
        assert_eq!(
            count,
            1,
            "{}: expected exactly one occurrence of {needle:?}, found {count}",
            original.display()
        );
        let start = matches[0].0;
        edits.push((start, start + needle.len(), replacement));
    }
    edits.sort_unstable_by_key(|edit| edit.0);
    for (start, end, replacement) in edits.into_iter().rev() {
        source.replace_range(start..end, replacement);
    }
    Some(source)
}
