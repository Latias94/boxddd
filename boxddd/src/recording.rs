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

impl RecordingActivity {
    fn is_active(&self) -> bool {
        self.state.get() != RecordingState::Detached
    }

    pub(crate) fn begin_step(&self) -> Result<()> {
        if self.is_active() {
            // An attached activity keeps the native buffer alive. Leave room for
            // a full u24 payload before the signed capacity doubling limit.
            let size = unsafe { ffi::b3Recording_GetSize(self.buffer.as_ptr()) };
            if !(0..=i32::MAX / 2 - (1 << 24)).contains(&size) {
                return Err(Error::AllocationFailed);
            }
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
    pub fn load_from_file(path: impl AsRef<Path>) -> Result<Self> {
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
            self.native_bytes().to_vec()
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
        Ok(unsafe { ffi::b3Recording_GetSize(self.raw_ptr()) }.max(0) as usize)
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
        Ok(self.native_bytes())
    }

    /// Copies the raw recording bytes into an owned vector.
    pub fn to_vec(&self) -> Result<Vec<u8>> {
        Ok(self.bytes()?.to_vec())
    }

    #[inline]
    fn native_bytes(&self) -> &[u8] {
        let size = unsafe { ffi::b3Recording_GetSize(self.raw_ptr()) }.max(0) as usize;
        let data = unsafe { ffi::b3Recording_GetData(self.raw_ptr()) };
        if data.is_null() || size == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(data, size) }
        }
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
            Ok(())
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
