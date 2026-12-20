use super::*;
use crate::core::foundation::{WorldSlotClassification, WorldSlotMutationGuard};
use crate::core::provenance::allocate_owner_token;
use crate::debug_draw::{create_debug_shape, destroy_debug_shape};
use creation_transaction::{CreationGuard, CreationPhase};

struct PreparedWorldDef(ffi::b3WorldDef);
impl WorldDef {
    fn prepare(&self) -> Result<PreparedWorldDef> {
        self.validate()?;
        self.validate_platform()?;
        let mut raw = unsafe { ffi::b3DefaultWorldDef() };
        raw.gravity = self.gravity.into_raw();
        raw.restitutionThreshold = self.restitution_threshold;
        raw.restitutionIterations = self.restitution_iterations;
        raw.enableRestitutionPropagation = self.enable_restitution_propagation;
        raw.isotropicInertiaTolerance = self.isotropic_inertia_tolerance;
        raw.hitEventThreshold = self.hit_event_threshold;
        raw.contactHertz = self.contact_hertz;
        raw.contactDampingRatio = self.contact_damping_ratio;
        raw.contactSpeed = self.contact_speed;
        raw.maximumLinearSpeed = self.maximum_linear_speed;
        raw.enableSleep = self.enable_sleep;
        raw.enableContinuous = self.enable_continuous;
        raw.workerCount = self.worker_count;
        raw.capacity = self.capacity.into_raw();
        raw.frictionCallback = None;
        raw.restitutionCallback = None;
        raw.enqueueTask = None;
        raw.finishTask = None;
        raw.userTaskContext = std::ptr::null_mut();
        raw.userData = std::ptr::null_mut();
        Ok(PreparedWorldDef(raw))
    }
}
impl PreparedWorldDef {
    fn create_native(self, owner: &WorldOwner) -> ffi::b3WorldId {
        let mut raw = self.0;
        raw.createDebugShape = Some(create_debug_shape);
        raw.destroyDebugShape = Some(destroy_debug_shape);
        raw.userDebugShapeContext =
            (&*owner.state.debug_shapes) as *const DebugShapeRegistry as *mut std::ffi::c_void;
        unsafe { create_world_raw(&raw) }
    }
}

struct WorldBootstrap<'a> {
    owner: Option<Box<WorldOwner>>,
    foundation: &'static Foundation,
    slots: &'a mut WorldSlotMutationGuard,
    baseline_count: i32,
    callbacks_installed: bool,
    slot_published: bool,
}

impl<'a> WorldBootstrap<'a> {
    fn new(
        owner: Box<WorldOwner>,
        foundation: &'static Foundation,
        slots: &'a mut WorldSlotMutationGuard,
        baseline_count: i32,
    ) -> Self {
        Self {
            owner: Some(owner),
            foundation,
            slots,
            baseline_count,
            callbacks_installed: false,
            slot_published: false,
        }
    }

    fn raw(&self) -> ffi::b3WorldId {
        self.owner.as_ref().expect("bootstrap owner is present").raw
    }

    fn install_callbacks(&mut self) {
        let owner = self.owner.as_ref().expect("bootstrap owner is present");
        owner.state.callbacks.install_raw_callbacks(owner.raw);
        self.callbacks_installed = true;
    }

    fn verify_postflight(&self) -> Result<()> {
        if !unsafe { ffi::b3World_IsValid(self.raw()) }
            || unsafe { ffi::b3GetWorldCount() } != self.baseline_count + 1
        {
            return Err(Error::NativeFailure);
        }
        Ok(())
    }
}

impl WorldBootstrap<'_> {
    fn rollback(&mut self, phase: CreationPhase) {
        if phase == CreationPhase::Publishing && !self.slot_published {
            self.foundation.poison();
        }
        let Some(mut owner) = self.owner.take() else {
            self.foundation.poison();
            return;
        };
        let raw = owner.raw;
        if !unsafe { ffi::b3World_IsValid(raw) } {
            self.foundation.poison();
            std::mem::forget(owner);
            return;
        }
        if self.callbacks_installed {
            let retired = owner.state.callbacks.clear_raw_callbacks(raw);
            let _ = retired.release_contained();
        }
        unsafe { ffi::b3DestroyWorld(raw) };
        let slot_restored = !self.slot_published || self.slots.retire(raw);
        let compensated = !unsafe { ffi::b3World_IsValid(raw) }
            && unsafe { ffi::b3GetWorldCount() } == self.baseline_count
            && slot_restored;
        #[cfg(test)]
        let compensated = compensated && !creation_transaction::force_compensation_mismatch();
        if !compensated {
            self.foundation.poison();
            std::mem::forget(owner);
            return;
        }
        cleanup_unpublished_world(&mut owner);
    }
}

impl World {
    pub(crate) fn create(foundation: &'static Foundation, def: WorldDef) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        let foundation_lease = foundation.acquire_ordinary()?;
        let def = def.prepare()?;
        let owner_token = allocate_owner_token()?;

        let storage = WorldStorage::new(owner_token);
        let callback_index = storage.callback_index();
        let callbacks = WorldCallbacks::new(callback_index.clone());
        let debug_shapes = Box::new(DebugShapeRegistry::new(
            owner_token.get(),
            callback_index,
            callbacks.invocation_slot(),
        ));
        let mut slot_guard = crate::core::foundation::world_slot_mutation_lock();

        let mut owner = Box::new(WorldOwner {
            raw: ffi::b3WorldId {
                index1: 0,
                generation: 0,
            },
            state: WorldState {
                query_scratch: QueryScratch::default(),
                draw_scratch: Vec::new(),
                phase: WorldPhase::Live,
                poisoned: Cell::new(false),
                storage,
                backing_quarantine: Vec::new(),
                callbacks,
                event_scratch: EventScratch::default(),
                active_recording: None,
                debug_shapes,
            },
            _foundation_lease: foundation_lease,
            _not_send_sync: PhantomData,
        });

        let baseline_count = unsafe { ffi::b3GetWorldCount() };
        if !(0..=ffi::B3_MAX_WORLDS as i32).contains(&baseline_count) {
            foundation.poison();
            cleanup_unpublished_world(&mut owner);
            return Err(Error::FoundationPoisoned);
        }
        if baseline_count == ffi::B3_MAX_WORLDS as i32 {
            cleanup_unpublished_world(&mut owner);
            return Err(Error::ObjectIdentityExhausted);
        }

        let raw = def.create_native(&owner);
        owner.raw = raw;
        let observed_count = unsafe { ffi::b3GetWorldCount() };
        let claim = match slot_guard.classify(raw) {
            WorldSlotClassification::Empty | WorldSlotClassification::Invalid => {
                if observed_count != baseline_count {
                    foundation.poison();
                    std::mem::forget(owner);
                    return Err(Error::FoundationPoisoned);
                }
                cleanup_unpublished_world(&mut owner);
                return Err(Error::ObjectIdentityExhausted);
            }
            WorldSlotClassification::Active => {
                foundation.poison();
                std::mem::forget(owner);
                return Err(Error::FoundationPoisoned);
            }
            WorldSlotClassification::Available(claim) => claim,
        };
        if !unsafe { ffi::b3World_IsValid(raw) } {
            if observed_count != baseline_count {
                foundation.poison();
                std::mem::forget(owner);
                return Err(Error::FoundationPoisoned);
            }
            cleanup_unpublished_world(&mut owner);
            return Err(Error::ObjectIdentityExhausted);
        }
        if observed_count != baseline_count + 1 {
            foundation.poison();
            std::mem::forget(owner);
            return Err(Error::FoundationPoisoned);
        }

        let mut bootstrap = CreationGuard::new(
            WorldBootstrap::new(owner, foundation, &mut slot_guard, baseline_count),
            WorldBootstrap::rollback,
        );
        #[cfg(test)]
        creation_transaction::inject_creation_failure(
            creation_transaction::CreationStage::AfterClaim,
        )?;
        let bound = bootstrap
            .value
            .slots
            .bind(claim, raw)
            .ok_or(Error::NativeFailure)?;
        #[cfg(test)]
        creation_transaction::inject_creation_failure(
            creation_transaction::CreationStage::AfterBind,
        )?;
        bootstrap.value.verify_postflight()?;
        bootstrap.value.install_callbacks();
        #[cfg(test)]
        creation_transaction::inject_creation_failure(
            creation_transaction::CreationStage::AfterPostflight,
        )?;
        #[cfg(test)]
        creation_transaction::inject_creation_failure(
            creation_transaction::CreationStage::BeforePublish,
        )?;
        bootstrap.commit(|state| {
            state.slots.publish(bound);
            state.slot_published = true;
        })?;
        Ok(World {
            owner: bootstrap.value.owner.take(),
        })
    }
}

#[cfg(not(feature = "double-precision"))]
#[inline]
unsafe fn create_world_raw(def: *const ffi::b3WorldDef) -> ffi::b3WorldId {
    unsafe { ffi::b3CreateWorld(def) }
}

#[cfg(feature = "double-precision")]
#[inline]
unsafe fn create_world_raw(def: *const ffi::b3WorldDef) -> ffi::b3WorldId {
    unsafe { ffi::b3CreateWorldDoublePrecision(def) }
}

fn native_world_count_allows_teardown(count: i32) -> bool {
    (1..=ffi::B3_MAX_WORLDS as i32).contains(&count)
}

impl Drop for World {
    fn drop(&mut self) {
        let Some(owner) = self.owner.take() else {
            return;
        };
        let cleanup = move || shutdown_world(owner);
        if callback_state::in_callback() {
            callback_state::defer_local_cleanup_or_retain(cleanup);
        } else {
            cleanup();
        }
    }
}

fn cleanup_unpublished_world(owner: &mut WorldOwner) {
    owner.state.debug_shapes.clear_all();
    owner.state.storage.finish_drop();
    owner.state.backing_quarantine.clear();
    owner.state.phase = WorldPhase::Destroyed;
}

fn shutdown_world(owner: Box<WorldOwner>) {
    let mut owner = callback_state::RetainOnUnwind::new(owner);
    let raw = owner.raw;
    let foundation = owner._foundation_lease.foundation();
    let owner_call_frame = callback_state::OwnerCallFrame::enter();
    if owner.state.phase != WorldPhase::Live {
        drop(owner_call_frame);
        owner.finish();
        return;
    }
    owner.state.phase = WorldPhase::Dropping;
    let debug_failure_generation = owner.state.debug_shapes.failure_generation();
    let (retired_callbacks, destroyed) = {
        let mut slot_guard = crate::core::foundation::world_slot_mutation_lock();
        if !slot_guard.contains(raw) {
            foundation.poison();
            drop(owner_call_frame);
            return;
        }
        let baseline_count = unsafe { ffi::b3GetWorldCount() };
        if !native_world_count_allows_teardown(baseline_count) {
            foundation.poison();
            drop(owner_call_frame);
            return;
        }
        crate::recording::stop_recording_owner(&mut owner.state);
        if unsafe { ffi::b3World_IsValid(raw) } {
            let retired_callbacks = owner.state.callbacks.clear_raw_callbacks(raw);
            unsafe { ffi::b3DestroyWorld(raw) };
            let destroyed = !unsafe { ffi::b3World_IsValid(raw) }
                && unsafe { ffi::b3GetWorldCount() } == baseline_count - 1
                && slot_guard.retire(raw);
            (Some(retired_callbacks), destroyed)
        } else {
            let _ = slot_guard.retire(raw);
            (None, false)
        }
    };
    if !destroyed {
        foundation.poison();
        drop(owner_call_frame);
        return;
    }
    owner.state.debug_shapes.clear_all();
    owner.state.storage.finish_drop();
    owner.state.backing_quarantine.clear();
    let mut cleanup_failed =
        owner.state.debug_shapes.failure_generation() != debug_failure_generation;
    owner.state.phase = WorldPhase::Destroyed;
    cleanup_failed |= retired_callbacks
        .expect("valid World destruction retired callbacks")
        .release_contained()
        .is_err();
    if cleanup_failed {
        foundation.poison();
    }
    drop(owner_call_frame);
    owner.finish();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::creation_transaction::{
        CreationStage, force_creation_failure, force_next_compensation_mismatch,
    };
    use std::process::Command;

    const WORLD_BOOTSTRAP_MISMATCH_ENV: &str = "BOXDDD_WORLD_BOOTSTRAP_MISMATCH";
    const WORLD_CAPACITY_ENV: &str = "BOXDDD_WORLD_CAPACITY";

    fn foundation() -> &'static Foundation {
        Foundation::initialize_default().unwrap()
    }

    #[test]
    fn native_world_creation_is_a_complete_operation() {
        let _: fn(PreparedWorldDef, &WorldOwner) -> ffi::b3WorldId =
            PreparedWorldDef::create_native;
    }

    #[test]
    fn world_teardown_rejects_invalid_native_count_ranges() {
        let maximum = ffi::B3_MAX_WORLDS as i32;
        assert!(native_world_count_allows_teardown(1));
        assert!(native_world_count_allows_teardown(maximum));
        for invalid in [i32::MIN, -1, 0, maximum + 1, i32::MAX] {
            assert!(!native_world_count_allows_teardown(invalid));
        }
    }

    #[test]
    fn creation_transaction_world_bootstrap_compensates_every_fallible_stage() {
        for stage in [
            CreationStage::AfterClaim,
            CreationStage::AfterBind,
            CreationStage::AfterPostflight,
            CreationStage::BeforePublish,
            CreationStage::BeforeCommitDisarm,
        ] {
            let foundation = foundation();
            let baseline = unsafe { ffi::b3GetWorldCount() };
            let activity_baseline = foundation.activity();
            force_creation_failure(stage);
            assert_eq!(
                foundation.create_world(foundation.world_def()).unwrap_err(),
                Error::NativeFailure
            );
            assert_eq!(unsafe { ffi::b3GetWorldCount() }, baseline);
            assert_eq!(foundation.activity(), activity_baseline);
            let world = foundation.create_world(foundation.world_def()).unwrap();
            assert_eq!(unsafe { ffi::b3GetWorldCount() }, baseline + 1);
            drop(world);
            assert_eq!(unsafe { ffi::b3GetWorldCount() }, baseline);
            assert_eq!(foundation.activity(), activity_baseline);
        }
    }

    #[test]
    fn creation_transaction_world_capacity_is_rejected_before_native_create() {
        if std::env::var_os(WORLD_CAPACITY_ENV).is_some() {
            let foundation = Foundation::initialize_default().unwrap();
            let baseline = unsafe { ffi::b3GetWorldCount() };
            let capacity = ffi::B3_MAX_WORLDS as i32;
            assert!((0..=capacity).contains(&baseline));
            let mut worlds = Vec::new();
            worlds.try_reserve((capacity - baseline) as usize).unwrap();
            for _ in baseline..capacity {
                worlds.push(foundation.create_world(foundation.world_def()).unwrap());
            }
            assert_eq!(unsafe { ffi::b3GetWorldCount() }, capacity);
            assert_eq!(
                foundation.create_world(foundation.world_def()).unwrap_err(),
                Error::ObjectIdentityExhausted
            );
            assert!(Foundation::get().is_ok());
            drop(worlds);
            assert_eq!(unsafe { ffi::b3GetWorldCount() }, baseline);
            return;
        }

        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "world::lifecycle::tests::creation_transaction_world_capacity_is_rejected_before_native_create",
                "--nocapture",
            ])
            .env(WORLD_CAPACITY_ENV, "1")
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn creation_transaction_world_bootstrap_mismatch_poisons_foundation() {
        if std::env::var_os(WORLD_BOOTSTRAP_MISMATCH_ENV).is_some() {
            let foundation = Foundation::initialize_default().unwrap();
            let baseline = unsafe { ffi::b3GetWorldCount() };
            force_creation_failure(CreationStage::AfterClaim);
            force_next_compensation_mismatch();
            assert_eq!(
                foundation.create_world(foundation.world_def()).unwrap_err(),
                Error::NativeFailure
            );
            assert_eq!(unsafe { ffi::b3GetWorldCount() }, baseline);
            assert_eq!(Foundation::get().unwrap_err(), Error::FoundationPoisoned);
            assert_eq!(
                foundation.create_world(foundation.world_def()).unwrap_err(),
                Error::FoundationPoisoned
            );
            return;
        }

        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "world::lifecycle::tests::creation_transaction_world_bootstrap_mismatch_poisons_foundation",
                "--nocapture",
            ])
            .env(WORLD_BOOTSTRAP_MISMATCH_ENV, "1")
            .status()
            .unwrap();
        assert!(status.success());
    }
}
