use crate::core::provenance::{ResourceToken, allocate_resource_token};
use crate::error::{Error, Result};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, RwLock};

thread_local! {
    static DEPTH: Cell<usize> = const { Cell::new(0) };
    static OWNER_CALL_FRAMES: RefCell<OwnerCallStack> = const {
        RefCell::new(OwnerCallStack::new())
    };
}

/// Prevent unwinding through C, including when a custom panic payload panics
/// in its destructor. Only the nested payload must be leaked in that case.
pub(crate) fn contain_panic<T>(call: impl FnOnce() -> T) -> Result<T> {
    catch_unwind(AssertUnwindSafe(call)).map_err(|payload| {
        let _guard = CallbackGuard::enter();
        if let Err(nested) = catch_unwind(AssertUnwindSafe(|| drop(payload))) {
            std::mem::forget(nested);
        }
        Error::CallbackPanicked
    })
}

type LocalCleanup = Box<dyn FnOnce() + 'static>;

/// Keeps a complete cleanup owner intact until its cleanup path explicitly finishes.
pub(crate) struct RetainOnUnwind<T> {
    value: Option<T>,
}

impl<T> RetainOnUnwind<T> {
    pub(crate) const fn new(value: T) -> Self {
        Self { value: Some(value) }
    }

    pub(crate) fn finish(mut self) {
        drop(
            self.value
                .take()
                .expect("cleanup owner finishes exactly once"),
        );
    }
}

impl<T> Deref for RetainOnUnwind<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        self.value
            .as_ref()
            .expect("cleanup owner is present until wrapper destruction")
    }
}

impl<T> DerefMut for RetainOnUnwind<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.value
            .as_mut()
            .expect("cleanup owner is present until wrapper destruction")
    }
}

impl<T> Drop for RetainOnUnwind<T> {
    fn drop(&mut self) {
        let Some(value) = self.value.take() else {
            return;
        };
        std::mem::forget(value);
    }
}

#[derive(Default)]
struct LocalCleanupQueue {
    pending: VecDeque<LocalCleanup>,
}

struct OwnerCallStack {
    active: usize,
    frames: Vec<LocalCleanupQueue>,
}

impl OwnerCallStack {
    const fn new() -> Self {
        Self {
            active: 0,
            frames: Vec::new(),
        }
    }
}

/// Outermost safe-call boundary for callback-time owner destruction.
///
/// Frames are thread-local because the complete owners retained here may be
/// intentionally `!Send`. Nested frames append to their parent; only the
/// outermost frame executes cleanup.
pub(crate) struct OwnerCallFrame {
    index: usize,
    _not_send: PhantomData<Rc<()>>,
}

impl OwnerCallFrame {
    pub(crate) fn enter() -> Self {
        let index = OWNER_CALL_FRAMES
            .try_with(|frames| {
                let mut frames = frames.borrow_mut();
                let index = frames.active;
                if index == frames.frames.len() {
                    frames.frames.push(LocalCleanupQueue::default());
                } else {
                    debug_assert!(frames.frames[index].pending.is_empty());
                }
                frames.active += 1;
                index
            })
            .unwrap_or(usize::MAX);
        Self {
            index,
            _not_send: PhantomData,
        }
    }
}

impl Drop for OwnerCallFrame {
    fn drop(&mut self) {
        if self.index == usize::MAX {
            return;
        }
        let merged_into_parent = OWNER_CALL_FRAMES
            .try_with(|frames| {
                let mut frames = frames.borrow_mut();
                debug_assert_eq!(frames.active, self.index + 1);
                if self.index == 0 {
                    return false;
                }
                let (parents, current) = frames.frames.split_at_mut(self.index);
                parents[self.index - 1]
                    .pending
                    .append(&mut current[0].pending);
                frames.active -= 1;
                true
            })
            .unwrap_or(true);

        if merged_into_parent {
            return;
        }

        loop {
            let cleanup = OWNER_CALL_FRAMES
                .try_with(|frames| {
                    let mut frames = frames.borrow_mut();
                    debug_assert_eq!(frames.active, 1);
                    frames.frames[0].pending.pop_front()
                })
                .ok()
                .flatten();
            let Some(cleanup) = cleanup else {
                break;
            };
            if contain_panic(cleanup).is_err()
                && let Ok(foundation) = crate::core::foundation::Foundation::get()
            {
                foundation.poison();
            }
        }

        let _ = OWNER_CALL_FRAMES.try_with(|frames| {
            let mut frames = frames.borrow_mut();
            debug_assert_eq!(frames.active, 1);
            debug_assert!(frames.frames[0].pending.is_empty());
            frames.active = 0;
        });
    }
}

/// Transfers a complete owner cleanup to the current thread's call frame.
///
/// The caller retains ownership when no frame exists, so it can deliberately
/// retain the complete capsule instead of running callback-time destruction.
pub(crate) fn try_defer_local_cleanup<C>(cleanup: C) -> std::result::Result<(), C>
where
    C: FnOnce() + 'static,
{
    let mut cleanup = Some(cleanup);
    let _ = OWNER_CALL_FRAMES.try_with(|frames| {
        let mut frames = frames.borrow_mut();
        let active = frames.active;
        if active > 0 {
            frames.frames[active - 1].pending.push_back(Box::new(
                cleanup.take().expect("cleanup is queued at most once"),
            ));
        }
    });
    match cleanup {
        None => Ok(()),
        Some(cleanup) => Err(cleanup),
    }
}

/// Without a frame, run cleanup directly unless a callback is still active.
pub(crate) fn defer_local_cleanup_or_retain<C>(cleanup: C)
where
    C: FnOnce() + 'static,
{
    if let Err(cleanup) = try_defer_local_cleanup(cleanup) {
        if in_callback() {
            std::mem::forget(cleanup);
        } else {
            cleanup();
        }
    }
}

pub struct CallbackGuard;

impl CallbackGuard {
    pub fn enter() -> Self {
        let _ = DEPTH.try_with(|depth| depth.set(depth.get().saturating_add(1)));
        Self
    }
}

impl Drop for CallbackGuard {
    fn drop(&mut self) {
        let _ = DEPTH.try_with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

#[inline]
pub(crate) fn in_callback() -> bool {
    DEPTH.try_with(|depth| depth.get() > 0).unwrap_or(false)
}

#[inline]
pub(crate) fn check_not_in_callback() -> crate::error::Result<()> {
    if in_callback() {
        Err(crate::error::Error::InCallback)
    } else {
        Ok(())
    }
}

#[derive(Debug, Default)]
pub(crate) struct LocalCallbackState {
    failure: Option<Error>,
}

impl LocalCallbackState {
    pub(crate) const fn new() -> Self {
        Self { failure: None }
    }

    #[inline]
    pub(crate) const fn has_failed(&self) -> bool {
        self.failure.is_some()
    }

    pub(crate) fn fail<R>(&mut self, error: Error, fallback: R) -> R {
        if self.failure.is_none() {
            self.failure = Some(error);
        }
        fallback
    }

    pub(crate) fn invoke<R: Copy>(&mut self, fallback: R, callback: impl FnOnce() -> R) -> R {
        if self.has_failed() {
            return fallback;
        }
        match contain_panic(|| {
            let _guard = CallbackGuard::enter();
            callback()
        }) {
            Ok(value) => value,
            Err(_) => self.fail(Error::CallbackPanicked, fallback),
        }
    }

    pub(crate) fn drain(&mut self) -> Result<()> {
        match self.failure.take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum CallbackFailure {
    Panicked = 1,
    InvalidHandle = 2,
    InvalidNativeInput = 3,
}

impl CallbackFailure {
    pub(crate) fn into_error(self) -> Error {
        match self {
            Self::Panicked => Error::CallbackPanicked,
            Self::InvalidHandle | Self::InvalidNativeInput => Error::NativeFailure,
        }
    }

    fn from_raw(value: u8) -> Option<Self> {
        match value {
            value if value == Self::Panicked as u8 => Some(Self::Panicked),
            value if value == Self::InvalidHandle as u8 => Some(Self::InvalidHandle),
            value if value == Self::InvalidNativeInput as u8 => Some(Self::InvalidNativeInput),
            _ => None,
        }
    }
}

const NO_SHARED_FAILURE: u8 = 0;

#[derive(Clone, Debug, Default)]
pub(crate) struct SharedCallbackState {
    inner: Arc<AtomicU8>,
}
impl SharedCallbackState {
    #[inline]
    pub(crate) fn has_failed(&self) -> bool {
        self.inner.load(Ordering::Acquire) != NO_SHARED_FAILURE
    }

    pub(crate) fn record(&self, failure: CallbackFailure) {
        let _ = self.inner.compare_exchange(
            NO_SHARED_FAILURE,
            failure as u8,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    pub(crate) fn invoke<R: Copy>(&self, fallback: R, callback: impl FnOnce() -> R) -> R {
        match contain_panic(|| {
            let _guard = CallbackGuard::enter();
            callback()
        }) {
            Ok(value) => value,
            Err(_) => {
                self.record(CallbackFailure::Panicked);
                fallback
            }
        }
    }

    pub(crate) fn invoke_while_clear<R: Copy>(
        &self,
        fallback: R,
        callback: impl FnOnce() -> R,
    ) -> R {
        if self.has_failed() {
            fallback
        } else {
            self.invoke(fallback, callback)
        }
    }

    pub(crate) fn drain(&self) -> Result<()> {
        let failure = self.inner.swap(NO_SHARED_FAILURE, Ordering::AcqRel);
        match CallbackFailure::from_raw(failure) {
            Some(failure) => Err(failure.into_error()),
            None => Ok(()),
        }
    }

    #[cfg(test)]
    pub(crate) fn result(&self) -> Result<()> {
        match CallbackFailure::from_raw(self.inner.load(Ordering::Acquire)) {
            Some(failure) => Err(failure.into_error()),
            None => Ok(()),
        }
    }

    #[inline]
    fn same_instance(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

/// World-owned installation point for the failure state of one native invocation.
///
/// Adapters snapshot the installed state before calling user code, so the slot's
/// lock is never held across a callback or a blocking task join.
#[derive(Clone, Debug, Default)]
pub(crate) struct CallbackInvocationSlot {
    state: Arc<RwLock<Option<SharedCallbackState>>>,
}

impl CallbackInvocationSlot {
    pub(crate) fn install(&self, state: SharedCallbackState) -> Result<CallbackInvocationGuard> {
        let mut installed = self.write();
        if installed.is_some() {
            return Err(Error::NativeFailure);
        }
        *installed = Some(state.clone());
        drop(installed);
        Ok(CallbackInvocationGuard {
            slot: self.clone(),
            state,
        })
    }

    #[inline]
    pub(crate) fn current(&self) -> Option<SharedCallbackState> {
        self.read().clone()
    }

    pub(crate) fn record(&self, failure: CallbackFailure) {
        if let Some(state) = self.current() {
            state.record(failure);
        }
    }

    pub(crate) fn invoke_while_clear<R: Copy>(
        &self,
        fallback: R,
        callback: impl FnOnce() -> R,
    ) -> R {
        self.current().map_or(fallback, |state| {
            state.invoke_while_clear(fallback, callback)
        })
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, Option<SharedCallbackState>> {
        self.state.read().unwrap_or_else(|error| error.into_inner())
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, Option<SharedCallbackState>> {
        self.state
            .write()
            .unwrap_or_else(|error| error.into_inner())
    }
}

#[derive(Debug)]
pub(crate) struct CallbackInvocationGuard {
    slot: CallbackInvocationSlot,
    state: SharedCallbackState,
}

impl Drop for CallbackInvocationGuard {
    fn drop(&mut self) {
        let mut installed = self.slot.write();
        if installed
            .as_ref()
            .is_some_and(|state| state.same_instance(&self.state))
        {
            *installed = None;
        }
    }
}

pub(crate) struct PendingCallback<T: ?Sized> {
    token: ResourceToken,
    callback: Arc<T>,
}

impl<T: ?Sized> PendingCallback<T> {
    pub(crate) fn new(callback: Arc<T>) -> Result<Self> {
        Ok(Self {
            token: allocate_resource_token()?,
            callback,
        })
    }
}

struct Registration<T: ?Sized> {
    token: Option<ResourceToken>,
    callback: Option<Arc<T>>,
}

pub(crate) struct RegisteredCallback<T: ?Sized> {
    registration: RwLock<Registration<T>>,
}

impl<T: ?Sized> Default for RegisteredCallback<T> {
    fn default() -> Self {
        Self {
            registration: RwLock::new(Registration {
                token: None,
                callback: None,
            }),
        }
    }
}

impl<T: ?Sized> RegisteredCallback<T> {
    pub(crate) fn publish(&self, pending: PendingCallback<T>) -> Option<Arc<T>> {
        let mut registration = self.write();
        registration.token = Some(pending.token);
        registration.callback.replace(pending.callback)
    }

    pub(crate) fn retire(&self) -> Option<Arc<T>> {
        let mut registration = self.write();
        registration.token = None;
        registration.callback.take()
    }

    pub(crate) fn snapshot(&self) -> Option<CallbackSnapshot<T>> {
        let registration = self.read();
        Some(CallbackSnapshot {
            token: registration.token?,
            callback: Arc::clone(registration.callback.as_ref()?),
        })
    }

    pub(crate) fn is_current(&self, snapshot: &CallbackSnapshot<T>) -> bool {
        self.read().token == Some(snapshot.token)
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, Registration<T>> {
        self.registration
            .read()
            .unwrap_or_else(|error| error.into_inner())
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, Registration<T>> {
        self.registration
            .write()
            .unwrap_or_else(|error| error.into_inner())
    }
}

pub(crate) fn release_callback_capture<T: ?Sized>(callback: Option<Arc<T>>) -> Result<()> {
    contain_panic(|| drop(callback))
}

pub(crate) struct CallbackSnapshot<T: ?Sized> {
    token: ResourceToken,
    callback: Arc<T>,
}

impl<T: ?Sized> Deref for CallbackSnapshot<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.callback
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use static_assertions::assert_not_impl_any;
    use std::cell::Cell;
    use std::sync::Barrier;
    use std::thread;

    assert_not_impl_any!(OwnerCallFrame: Send, Sync);

    #[test]
    fn local_state_preserves_first_failure_and_drains_once() {
        let mut state = LocalCallbackState::new();

        assert!(!state.has_failed());
        assert!(!state.fail(Error::NativeFailure, false));
        assert!(!state.fail(Error::CallbackPanicked, false));
        assert_eq!(state.drain(), Err(Error::NativeFailure));
        assert_eq!(state.drain(), Ok(()));
    }

    #[test]
    fn cleanup_owner_releases_only_after_explicit_finish() {
        struct DropProbe(Rc<Cell<usize>>);

        impl Drop for DropProbe {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }

        let normal_drops = Rc::new(Cell::new(0));
        RetainOnUnwind::new(DropProbe(Rc::clone(&normal_drops))).finish();
        assert_eq!(normal_drops.get(), 1);

        let unfinished_drops = Rc::new(Cell::new(0));
        drop(RetainOnUnwind::new(DropProbe(Rc::clone(&unfinished_drops))));
        assert_eq!(unfinished_drops.get(), 0);

        let unwind_drops = Rc::new(Cell::new(0));
        let unwind_probe = Rc::clone(&unwind_drops);
        assert!(
            catch_unwind(AssertUnwindSafe(move || {
                let _owner = RetainOnUnwind::new(DropProbe(unwind_probe));
                panic!("injected cleanup unwind");
            }))
            .is_err()
        );
        assert_eq!(unwind_drops.get(), 0);

        struct FinishDuringDrop<T>(Option<RetainOnUnwind<T>>);

        impl<T> Drop for FinishDuringDrop<T> {
            fn drop(&mut self) {
                self.0.take().expect("test cleanup finishes once").finish();
            }
        }

        let ambient_unwind_drops = Rc::new(Cell::new(0));
        let ambient_probe = Rc::clone(&ambient_unwind_drops);
        assert!(
            catch_unwind(AssertUnwindSafe(move || {
                let _cleanup =
                    FinishDuringDrop(Some(RetainOnUnwind::new(DropProbe(ambient_probe))));
                panic!("injected outer unwind");
            }))
            .is_err()
        );
        assert_eq!(ambient_unwind_drops.get(), 1);
    }

    #[test]
    fn local_state_contains_panics_and_enters_callback_scope() {
        let mut state = LocalCallbackState::new();
        let in_scope = state.invoke(false, in_callback);
        assert!(in_scope);

        assert!(!state.invoke(false, || panic!("injected local callback panic")));
        assert_eq!(state.drain(), Err(Error::CallbackPanicked));
    }

    #[test]
    fn shared_state_preserves_first_failure_across_clones() {
        let state = SharedCallbackState::default();
        let clone = state.clone();

        clone.record(CallbackFailure::InvalidHandle);
        state.record(CallbackFailure::Panicked);
        assert_eq!(state.drain(), Err(Error::NativeFailure));
        assert_eq!(clone.drain(), Ok(()));
    }

    #[test]
    fn shared_state_can_run_required_cleanup_after_failure() {
        let state = SharedCallbackState::default();
        state.record(CallbackFailure::Panicked);
        let mut ran = false;

        state.invoke((), || ran = true);

        assert!(ran);
        assert_eq!(state.drain(), Err(Error::CallbackPanicked));
    }

    #[test]
    fn invocation_slot_installs_one_state_and_detaches_with_its_guard() {
        let slot = CallbackInvocationSlot::default();
        let state = SharedCallbackState::default();
        let guard = slot.install(state.clone()).unwrap();

        slot.record(CallbackFailure::InvalidHandle);
        assert_eq!(state.result(), Err(Error::NativeFailure));
        assert_eq!(
            slot.install(SharedCallbackState::default()).unwrap_err(),
            Error::NativeFailure
        );

        drop(guard);
        assert!(slot.current().is_none());
        assert!(slot.install(SharedCallbackState::default()).is_ok());
    }

    #[test]
    fn shared_state_chooses_one_stable_winner_under_a_real_thread_race() {
        let state = SharedCallbackState::default();
        let barrier = Arc::new(Barrier::new(3));
        let panicked = {
            let state = state.clone();
            let barrier = Arc::clone(&barrier);
            thread::spawn(move || {
                barrier.wait();
                state.record(CallbackFailure::Panicked);
            })
        };
        let invalid = {
            let state = state.clone();
            let barrier = Arc::clone(&barrier);
            thread::spawn(move || {
                barrier.wait();
                state.record(CallbackFailure::InvalidHandle);
            })
        };

        barrier.wait();
        panicked.join().unwrap();
        invalid.join().unwrap();

        let winner = state.result();
        assert!(matches!(
            &winner,
            Err(Error::CallbackPanicked | Error::NativeFailure)
        ));
        assert_eq!(state.result(), winner);
    }

    #[test]
    fn nested_owner_frames_merge_fifo_and_drain_to_a_fixed_point() {
        let events = Rc::new(RefCell::new(Vec::new()));
        let outer = OwnerCallFrame::enter();
        let outer_events = Rc::clone(&events);
        assert!(
            try_defer_local_cleanup(move || {
                outer_events.borrow_mut().push("outer");
                let follow_up_events = Rc::clone(&outer_events);
                assert!(
                    try_defer_local_cleanup(move || {
                        follow_up_events.borrow_mut().push("follow-up");
                    })
                    .is_ok()
                );
            })
            .is_ok()
        );

        {
            let _inner = OwnerCallFrame::enter();
            let inner_events = Rc::clone(&events);
            assert!(
                try_defer_local_cleanup(move || {
                    inner_events.borrow_mut().push("inner");
                })
                .is_ok()
            );
        }
        assert!(events.borrow().is_empty());

        drop(outer);
        assert_eq!(&*events.borrow(), &["outer", "inner", "follow-up"]);
    }

    #[test]
    fn cleanup_without_a_local_frame_is_retained_in_callbacks() {
        let _guard = CallbackGuard::enter();
        defer_local_cleanup_or_retain(|| panic!("callback-time destruction"));
    }

    #[test]
    fn cleanup_without_a_local_frame_runs_outside_callbacks() {
        let dropped = Rc::new(Cell::new(false));
        let captured = Rc::clone(&dropped);

        defer_local_cleanup_or_retain(move || captured.set(true));

        assert!(dropped.get());
    }

    #[test]
    fn registered_callback_snapshots_release_the_registry_lock() {
        type Callback = dyn Fn() -> usize + Send + Sync;
        let registration = RegisteredCallback::<Callback>::default();
        let pending = PendingCallback::new(Arc::new(|| 7_usize) as Arc<Callback>).unwrap();
        assert!(registration.publish(pending).is_none());

        let old = registration.snapshot().unwrap();
        assert_eq!(old(), 7);
        let replacement = PendingCallback::new(Arc::new(|| 11_usize) as Arc<Callback>).unwrap();
        let previous = registration.publish(replacement);
        release_callback_capture(previous).unwrap();

        assert!(!registration.is_current(&old));
        assert_eq!(registration.snapshot().unwrap()(), 11);
        let previous = registration.retire();
        release_callback_capture(previous).unwrap();
        assert!(registration.snapshot().is_none());
    }
}
