mod replay;

#[doc(inline)]
pub use replay::{
    RecPlayer, RecPlayerInfo, RecQueryHit, RecQueryInfo, RecQueryType, ReplayWorldId,
};

use crate::core::foundation::Foundation;
use crate::core::{callback_state, validation};
use crate::error::{Error, InvalidValueReason, Result};
use crate::world::World;
use boxddd_sys::ffi;
use std::cell::Cell;
use std::ffi::CString;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::ptr::NonNull;
use std::rc::Rc;

/// Owning handle for a Box3D recording stream.
///
/// Populate it through [`World::record`] before replay. While attached, reads
/// fail with [`Error::RecordingInUse`]. If the native recorder overflows, reads
/// and finalization fail with [`Error::AllocationFailed`] until a new session
/// resets the buffer.
#[derive(Debug)]
pub struct Recording {
    owner: Option<RecordingOwner>,
}

#[derive(Debug)]
struct RecordingOwner {
    raw: NonNull<ffi::b3Recording>,
    activity: Option<Rc<RecordingActivity>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RecordingState {
    Attached,
    Stepping,
    Detached,
}

/// One identity per attachment. A delayed stop can never affect a later
/// recording, even if the world or recording buffer is reused.
#[derive(Debug)]
pub(crate) struct RecordingActivity {
    world: ffi::b3WorldId,
    state: Cell<RecordingState>,
    buffer: NonNull<ffi::b3Recording>,
}

// A negative size is the native recorder's latched growth or payload overflow.
fn recording_size(buffer: NonNull<ffi::b3Recording>) -> Result<usize> {
    let raw_size = unsafe { ffi::b3Recording_GetSize(buffer.as_ptr()) };
    usize::try_from(raw_size).map_err(|_| Error::AllocationFailed)
}

impl RecordingActivity {
    fn is_active(&self) -> bool {
        self.state.get() != RecordingState::Detached
    }

    pub(crate) fn check_step_ready(&self) -> Result<()> {
        // Leave room for a full u24 payload before the signed capacity doubling limit.
        if self.is_active() && recording_size(self.buffer)? > i32::MAX as usize / 2 - (1 << 24) {
            return Err(Error::AllocationFailed);
        }
        Ok(())
    }

    pub(crate) fn begin_step(&self) -> Result<()> {
        self.check_step_ready()?;
        if self.is_active() {
            self.state.set(RecordingState::Stepping);
        }
        Ok(())
    }

    pub(crate) fn end_step(&self) {
        if self.state.get() == RecordingState::Stepping {
            self.state.set(RecordingState::Attached);
        }
    }

    fn stop(&self) -> bool {
        match self.state.get() {
            RecordingState::Detached => return true,
            // StopRecording silently refuses a locked world. Never release
            // its buffer until the native step has returned.
            RecordingState::Stepping => return false,
            RecordingState::Attached => {}
        }
        if unsafe { ffi::b3World_IsValid(self.world) } {
            unsafe { ffi::b3World_StopRecording(self.world) };
        }
        self.state.set(RecordingState::Detached);
        true
    }
}

impl Recording {
    /// Creates a recording buffer with Box3D's default initial capacity.
    pub fn new() -> Result<Self> {
        Self::with_capacity(0)
    }

    /// Creates a recording buffer with an optional initial byte capacity.
    pub fn with_capacity(byte_capacity: usize) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        if byte_capacity > i32::MAX as usize / 2 {
            return Err(validation::invalid(
                "recording.byte_capacity",
                InvalidValueReason::OutOfRange,
            ));
        }
        let byte_capacity = validation::count_i32("recording.byte_capacity", byte_capacity)?;
        let _call = Foundation::enter_transient_call()?;
        let raw = unsafe { ffi::b3CreateRecording(byte_capacity) };
        Ok(Self {
            owner: Some(RecordingOwner {
                raw: NonNull::new(raw).ok_or(Error::NativeFailure)?,
                activity: None,
            }),
        })
    }

    /// Loads a recording buffer from a file.
    ///
    /// # Safety
    /// The file must contain an unmodified recording produced by a compatible
    /// Box3D version and remain unchanged during loading. Replay dispatches
    /// native calls whose preconditions cannot be verified from untrusted data.
    pub unsafe fn load_from_file(path: impl AsRef<Path>) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        let path = path_to_cstring(path)?;
        let _call = Foundation::enter_transient_call()?;
        let raw = unsafe { ffi::b3LoadRecordingFromFile(path.as_ptr()) };
        Ok(Self {
            owner: Some(RecordingOwner {
                raw: NonNull::new(raw).ok_or(Error::RecordingIoFailed)?,
                activity: None,
            }),
        })
    }

    /// Saves the current recording bytes to a file.
    ///
    /// Returns [`Error::RecordingInUse`] while a world is writing to this recording.
    pub fn save_to_file(&self, path: impl AsRef<Path>) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let path = path.as_ref();
        let bytes = {
            let _call = Foundation::enter_transient_call()?;
            self.check_inactive()?;
            self.native_bytes()?.to_vec()
        };

        let mut file = File::create(path).map_err(|_| Error::RecordingIoFailed)?;
        file.write_all(&bytes)
            .and_then(|_| file.flush())
            .map_err(|_| Error::RecordingIoFailed)
    }

    /// Returns the number of bytes currently stored in the recording buffer.
    ///
    /// Returns [`Error::RecordingInUse`] while a world is writing to this recording.
    pub fn len(&self) -> Result<usize> {
        let _call = Foundation::enter_transient_call()?;
        self.check_inactive()?;
        recording_size(self.owner().raw)
    }

    /// Returns whether the recording buffer currently has no bytes.
    pub fn is_empty(&self) -> Result<bool> {
        Ok(self.len()? == 0)
    }

    /// Borrows the raw recording bytes.
    ///
    /// Returns [`Error::RecordingInUse`] while a world is writing to this recording.
    pub fn bytes(&self) -> Result<&[u8]> {
        let _call = Foundation::enter_transient_call()?;
        self.check_inactive()?;
        self.native_bytes()
    }

    /// Copies the raw recording bytes into an owned vector.
    pub fn to_vec(&self) -> Result<Vec<u8>> {
        Ok(self.bytes()?.to_vec())
    }

    #[inline]
    fn native_bytes(&self) -> Result<&[u8]> {
        let size = recording_size(self.owner().raw)?;
        if size == 0 {
            return Ok(&[]);
        }
        let data = unsafe { ffi::b3Recording_GetData(self.raw_ptr()) };
        if data.is_null() {
            return Err(Error::AllocationFailed);
        }
        Ok(unsafe { std::slice::from_raw_parts(data, size) })
    }

    fn check_inactive(&self) -> Result<()> {
        if self
            .owner()
            .activity
            .as_deref()
            .is_some_and(RecordingActivity::is_active)
        {
            Err(Error::RecordingInUse)
        } else {
            Ok(())
        }
    }

    fn owner(&self) -> &RecordingOwner {
        self.owner
            .as_ref()
            .expect("Recording owner is present outside destruction")
    }

    fn raw_ptr(&self) -> *mut ffi::b3Recording {
        self.owner().raw.as_ptr()
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        let Some(owner) = self.owner.take() else {
            return;
        };
        let stepping = owner
            .activity
            .as_ref()
            .is_some_and(|a| a.state.get() == RecordingState::Stepping);
        let cleanup = move || destroy_recording(owner);
        if callback_state::in_callback() || stepping {
            callback_state::defer_local_cleanup_or_retain(cleanup);
        } else {
            cleanup();
        }
    }
}

fn destroy_recording(owner: RecordingOwner) {
    let owner = callback_state::RetainOnUnwind::new(owner);
    if owner
        .activity
        .as_ref()
        .is_some_and(|activity| !activity.stop())
    {
        return; // Retain the owner if native detachment could not complete.
    }
    unsafe { ffi::b3DestroyRecording(owner.raw.as_ptr()) };
    owner.finish();
}

/// A mutable world borrow that records every native mutation into a [`Recording`].
///
/// Dropping an unfinished session stops recording before releasing either borrow.
///
/// ```compile_fail
/// use boxddd::{Foundation, Recording};
///
/// let foundation = Foundation::initialize_default().unwrap();
/// let mut world = foundation.create_world(foundation.world_def()).unwrap();
/// let mut recording = Recording::new().unwrap();
/// let mut session = world.record(&mut recording).unwrap();
/// let _second = world.record(&mut recording);
/// session.finish().unwrap();
/// ```
#[must_use = "recording remains active until the session is finished or dropped"]
#[derive(Debug)]
pub struct RecordingSession<'a> {
    world: &'a mut World,
    _recording: &'a mut Recording,
    activity: Rc<RecordingActivity>,
}

impl RecordingSession<'_> {
    /// Returns the borrowed world. Replacing it does not transfer recording
    /// to the replacement. The session always stops the original attachment.
    pub fn world(&mut self) -> &mut World {
        self.world
    }

    /// Stops recording and finalizes the recording stream.
    pub fn finish(self) -> Result<()> {
        callback_state::check_not_in_callback()?;
        // Check owner health only when the borrow still points at our attachment.
        if self
            .world
            .state()
            .active_recording
            .as_ref()
            .is_some_and(|current| Rc::ptr_eq(current, &self.activity))
        {
            self.world.check_world_valid()?;
        }
        if self.activity.stop() {
            // Stop writes the registry and may itself latch an overflow.
            recording_size(self.activity.buffer).map(|_| ())
        } else {
            Err(Error::RecordingInUse)
        }
    }
}

impl Drop for RecordingSession<'_> {
    fn drop(&mut self) {
        if callback_state::in_callback() {
            let activity = Rc::clone(&self.activity);
            callback_state::defer_local_cleanup_or_retain(move || {
                activity.stop();
            });
        } else {
            let _call = callback_state::OwnerCallFrame::enter();
            self.activity.stop();
        }
    }
}

impl World {
    /// Starts recording world mutations into `recording`.
    ///
    /// Returns [`Error::RecordingInUse`] if this world or `recording` is already attached to an
    /// active recording session.
    pub fn record<'a>(&'a mut self, recording: &'a mut Recording) -> Result<RecordingSession<'a>> {
        let _call = self.enter_world_call()?;
        let raw = self.raw();
        if self
            .state()
            .active_recording
            .as_ref()
            .is_some_and(|activity| activity.is_active())
        {
            return Err(Error::RecordingInUse);
        }
        recording.check_inactive()?;
        let activity = Rc::new(RecordingActivity {
            world: raw,
            buffer: recording.owner().raw,
            state: Cell::new(RecordingState::Attached),
        });
        recording.owner.as_mut().expect("live recording").activity = Some(Rc::clone(&activity));
        self.state_mut().active_recording = Some(Rc::clone(&activity));
        unsafe { ffi::b3World_StartRecording(raw, recording.raw_ptr()) };
        Ok(RecordingSession {
            world: self,
            _recording: recording,
            activity,
        })
    }
}

pub(crate) fn stop_recording_owner(state: &mut crate::world::WorldState) {
    if let Some(activity) = state.active_recording.take() {
        activity.stop();
    }
}

fn path_to_cstring(path: impl AsRef<Path>) -> Result<CString> {
    let path = path.as_ref().as_os_str();
    #[cfg(unix)]
    let bytes = std::os::unix::ffi::OsStrExt::as_bytes(path);
    #[cfg(not(unix))]
    let bytes = path
        .to_str()
        .ok_or_else(|| validation::invalid("recording.path", InvalidValueReason::Malformed))?
        .as_bytes();
    CString::new(bytes)
        .map_err(|_| validation::invalid("recording.path", InvalidValueReason::InteriorNul))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_payload_overflow_reaches_all_recording_consumers() -> Result<()> {
        unsafe extern "C" {
            fn b3RecCommitRecord(
                rec: *mut ffi::b3Recording,
                opcode: u8,
                payload: *const u8,
                size: i32,
            );
        }
        let f = Foundation::initialize_default()?;
        let mut world = f.create_world(f.world_def())?;
        let mut recording = Recording::with_capacity(16)?;
        let mut session = world.record(&mut recording)?;
        let payload = vec![0; 1 << 24];
        // The recorder rejects this payload before any opcode can be appended.
        unsafe {
            b3RecCommitRecord(
                session.activity.buffer.as_ptr(),
                0,
                payload.as_ptr(),
                payload.len() as i32,
            )
        };
        let error = Error::AllocationFailed;
        assert_eq!(
            session.world().check_step_ready(0.01, 1).unwrap_err(),
            error
        );
        assert_eq!(session.world().step(0.01, 1).unwrap_err(), error);
        assert_eq!(session.finish().unwrap_err(), error);
        assert_eq!(recording.len().unwrap_err(), error);
        assert_eq!(recording.bytes().unwrap_err(), error);
        assert_eq!(recording.to_vec().unwrap_err(), error);
        assert_eq!(recording.save_to_file("").unwrap_err(), error);
        assert_eq!(f.create_replay_player(&recording, 1).unwrap_err(), error);
        assert_eq!(f.validate_replay(&recording, 1).unwrap_err(), error);
        world.record(&mut recording)?.finish()?;
        assert!(!recording.is_empty()?);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn recording_paths_preserve_non_utf8_bytes() {
        use std::os::unix::ffi::OsStrExt;
        let bytes = b"recording-\xff.bin";
        let path = std::ffi::OsStr::from_bytes(bytes);
        assert_eq!(path_to_cstring(path).unwrap().as_bytes(), bytes);
    }

    #[test]
    fn recording_paths_preserve_context() {
        assert_eq!(
            path_to_cstring("invalid\0path"),
            Err(Error::InvalidValue {
                context: "recording.path",
                reason: InvalidValueReason::InteriorNul,
            })
        );
    }
}
