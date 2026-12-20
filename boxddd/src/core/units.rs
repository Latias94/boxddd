use crate::core::foundation::ReplayLease;
use crate::error::{Error, Result};
use boxddd_sys::ffi;

pub(crate) fn verify_replay_scale(lease: &ReplayLease, expected: f32) -> Result<()> {
    verify_observed(lease, expected)
}

pub(crate) fn restore_foundation_scale(lease: &ReplayLease) -> Result<()> {
    let expected = lease.foundation().config().length_units_per_meter;
    unsafe { ffi::b3SetLengthUnitsPerMeter(expected) };
    verify_observed(lease, expected)
}

fn verify_observed(lease: &ReplayLease, expected: f32) -> Result<()> {
    let observed = unsafe { ffi::b3GetLengthUnitsPerMeter() };
    if observed.to_bits() == expected.to_bits() {
        Ok(())
    } else {
        lease.foundation().poison();
        Err(Error::FoundationPoisoned)
    }
}

#[cfg(test)]
#[test]
fn scale_mismatch_poisons_the_process_after_replay() {
    const KEY: &str = "BOXDDD_TEST_SCALE_MISMATCH";
    if std::env::var_os(KEY).is_none() {
        assert!(
            std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "core::units::scale_mismatch_poisons_the_process_after_replay"
                ])
                .env(KEY, "1")
                .status()
                .unwrap()
                .success()
        );
        return;
    }
    let foundation = crate::Foundation::initialize_default().unwrap();
    let lease = foundation.acquire_replay().unwrap();
    assert_eq!(verify_observed(&lease, 2.0), Err(Error::FoundationPoisoned));
    drop(lease);
    assert_eq!(
        foundation.create_world(foundation.world_def()).unwrap_err(),
        Error::FoundationPoisoned
    );
}
