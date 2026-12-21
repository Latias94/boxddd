use super::storage::{AvailableIdentity, IdentityClassification};
use crate::error::{Error, Result};
use crate::types::{BodyKey, JointKey, ShapeKey};
use boxddd_sys::ffi;
use std::cell::Cell;

pub(crate) enum BodyNative {}
pub(crate) enum ShapeNative {}
pub(crate) enum JointNative {}

pub(crate) enum CompensationProof {
    RestoresFullSemantics,
    CannotVerifyFullRestoration,
}

pub(crate) trait NativeResource {
    type Raw: Copy;
    type Key: Copy;
    type Compensation: Copy;

    fn compensation_proof(compensation: Self::Compensation) -> CompensationProof;

    fn is_empty(raw: Self::Raw) -> bool;
    fn world_slot(raw: Self::Raw) -> u16;
    unsafe fn is_valid(raw: Self::Raw) -> bool;
    unsafe fn world(raw: Self::Raw) -> ffi::b3WorldId;
    unsafe fn destroy(raw: Self::Raw, compensation: Self::Compensation);
}

impl NativeResource for BodyNative {
    type Raw = ffi::b3BodyId;
    type Key = BodyKey;
    type Compensation = ();

    fn compensation_proof((): ()) -> CompensationProof {
        CompensationProof::RestoresFullSemantics
    }

    fn is_empty(raw: Self::Raw) -> bool {
        raw.index1 == 0
    }

    fn world_slot(raw: Self::Raw) -> u16 {
        raw.world0
    }

    unsafe fn is_valid(raw: Self::Raw) -> bool {
        unsafe { ffi::b3Body_IsValid(raw) }
    }

    unsafe fn world(raw: Self::Raw) -> ffi::b3WorldId {
        unsafe { ffi::b3Body_GetWorld(raw) }
    }

    unsafe fn destroy(raw: Self::Raw, (): Self::Compensation) {
        unsafe { ffi::b3DestroyBody(raw) };
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ShapeCompensation {
    pub update_mass: bool,
    pub had_custom_mass: bool,
}

impl NativeResource for ShapeNative {
    type Raw = ffi::b3ShapeId;
    type Key = ShapeKey;
    type Compensation = ShapeCompensation;

    fn compensation_proof(c: Self::Compensation) -> CompensationProof {
        if c.update_mass && !c.had_custom_mass {
            CompensationProof::RestoresFullSemantics
        } else {
            CompensationProof::CannotVerifyFullRestoration
        }
    }

    fn is_empty(raw: Self::Raw) -> bool {
        raw.index1 == 0
    }

    fn world_slot(raw: Self::Raw) -> u16 {
        raw.world0
    }

    unsafe fn is_valid(raw: Self::Raw) -> bool {
        unsafe { ffi::b3Shape_IsValid(raw) }
    }

    unsafe fn world(raw: Self::Raw) -> ffi::b3WorldId {
        unsafe { ffi::b3Shape_GetWorld(raw) }
    }

    unsafe fn destroy(raw: Self::Raw, compensation: Self::Compensation) {
        unsafe { ffi::b3DestroyShape(raw, compensation.update_mass) };
        #[cfg(test)]
        crate::shapes::record_shape_drop(crate::shapes::ShapeDropEvent::NativeShape);
    }
}

impl NativeResource for JointNative {
    type Raw = ffi::b3JointId;
    type Key = JointKey;
    type Compensation = ();

    fn compensation_proof((): ()) -> CompensationProof {
        CompensationProof::CannotVerifyFullRestoration
    }

    fn is_empty(raw: Self::Raw) -> bool {
        raw.index1 == 0
    }

    fn world_slot(raw: Self::Raw) -> u16 {
        raw.world0
    }

    unsafe fn is_valid(raw: Self::Raw) -> bool {
        unsafe { ffi::b3Joint_IsValid(raw) }
    }

    unsafe fn world(raw: Self::Raw) -> ffi::b3WorldId {
        unsafe { ffi::b3Joint_GetWorld(raw) }
    }

    unsafe fn destroy(raw: Self::Raw, (): Self::Compensation) {
        unsafe { ffi::b3DestroyJoint(raw, false) };
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CreationPhase {
    Claimed,
    Publishing,
    Committed,
}

/// Owns a verified native allocation until its Rust state is fully published.
/// Publication may partially mutate storage, so unwinding there requires
/// either verified restoration or poisoning the owner.
pub(crate) struct CreationGuard<T> {
    pub(crate) value: T,
    phase: CreationPhase,
    rollback: fn(&mut T, CreationPhase),
}
impl<T> CreationGuard<T> {
    pub(crate) fn new(value: T, rollback: fn(&mut T, CreationPhase)) -> Self {
        Self {
            value,
            phase: CreationPhase::Claimed,
            rollback,
        }
    }
    pub(crate) fn commit<R>(&mut self, publish: impl FnOnce(&mut T) -> R) -> Result<R> {
        self.phase = CreationPhase::Publishing;
        let result = publish(&mut self.value);
        #[cfg(test)]
        inject_creation_failure(CreationStage::BeforeCommitDisarm)?;
        self.phase = CreationPhase::Committed;
        Ok(result)
    }
}
impl<T> Drop for CreationGuard<T> {
    fn drop(&mut self) {
        if self.phase != CreationPhase::Committed {
            (self.rollback)(&mut self.value, self.phase)
        }
    }
}

pub(crate) struct NativeCreationInput<'a, K: NativeResource> {
    raw: K::Raw,
    compensation: K::Compensation,
    target_world: ffi::b3WorldId,
    owner_poisoned: &'a Cell<bool>,
    identity: IdentityClassification<K::Key>,
}

impl<'a, K: NativeResource> NativeCreationInput<'a, K> {
    pub(crate) fn new(
        raw: K::Raw,
        compensation: K::Compensation,
        target_world: ffi::b3WorldId,
        owner_poisoned: &'a Cell<bool>,
        identity: IdentityClassification<K::Key>,
    ) -> Self {
        Self {
            raw,
            compensation,
            target_world,
            owner_poisoned,
            identity,
        }
    }
}

pub(crate) struct NativeClaim<'a, K: NativeResource> {
    pub(crate) candidate: CreationGuard<NativeCandidate<'a, K>>,
    pub(crate) available: AvailableIdentity<K::Key>,
}
pub(crate) struct NativeCandidate<'a, K: NativeResource> {
    raw: K::Raw,
    compensation: K::Compensation,
    target_world: ffi::b3WorldId,
    owner_poisoned: &'a Cell<bool>,
}
impl<'a, K: NativeResource> NativeCandidate<'a, K> {
    pub(crate) fn new(
        raw: K::Raw,
        compensation: K::Compensation,
        target_world: ffi::b3WorldId,
        owner_poisoned: &'a Cell<bool>,
    ) -> Self {
        Self {
            raw,
            compensation,
            target_world,
            owner_poisoned,
        }
    }
    pub(crate) fn claim(
        self,
        identity: IdentityClassification<K::Key>,
    ) -> Result<NativeClaim<'a, K>> {
        if K::is_empty(self.raw) || !unsafe { K::is_valid(self.raw) } {
            return Err(Error::ObjectIdentityExhausted);
        }
        if self.target_world.index1.checked_sub(1) != Some(K::world_slot(self.raw))
            || !same_world(unsafe { K::world(self.raw) }, self.target_world)
            || matches!(identity, IdentityClassification::Active)
        {
            self.owner_poisoned.set(true);
            return Err(Error::OwnerPoisoned);
        }
        let candidate = CreationGuard::new(self, Self::rollback);
        let IdentityClassification::Available(available) = identity else {
            return Err(Error::ObjectIdentityExhausted);
        };
        Ok(NativeClaim {
            candidate,
            available,
        })
    }
    fn rollback(&mut self, phase: CreationPhase) {
        unsafe { K::destroy(self.raw, self.compensation) };
        #[cfg(test)]
        if force_compensation_mismatch() {
            self.owner_poisoned.set(true);
        }
        if phase == CreationPhase::Publishing
            || unsafe { K::is_valid(self.raw) }
            || matches!(
                K::compensation_proof(self.compensation),
                CompensationProof::CannotVerifyFullRestoration
            )
        {
            self.owner_poisoned.set(true);
        }
    }
}
pub(crate) fn finish_native_creation<K, Context, BoundState, Output>(
    input: NativeCreationInput<'_, K>,
    context: &mut Context,
    bind: impl FnOnce(&mut Context, K::Raw, AvailableIdentity<K::Key>) -> Result<BoundState>,
    postflight: impl FnOnce(&mut Context, K::Raw) -> Result<()>,
    publish: impl FnOnce(&mut Context, K::Raw, BoundState) -> Output,
) -> Result<Output>
where
    K: NativeResource,
{
    let NativeCreationInput {
        raw,
        compensation,
        target_world,
        owner_poisoned,
        identity,
    } = input;
    let NativeClaim {
        mut candidate,
        available,
    } = NativeCandidate::<K>::new(raw, compensation, target_world, owner_poisoned)
        .claim(identity)?;
    #[cfg(test)]
    inject_creation_failure(CreationStage::AfterClaim)?;
    let bound = bind(context, raw, available)?;

    #[cfg(test)]
    inject_creation_failure(CreationStage::AfterBind)?;
    postflight(context, raw)?;
    #[cfg(test)]
    inject_creation_failure(CreationStage::AfterPostflight)?;
    #[cfg(test)]
    inject_creation_failure(CreationStage::BeforePublish)?;
    candidate.commit(|_| publish(context, raw, bound))
}

fn same_world(left: ffi::b3WorldId, right: ffi::b3WorldId) -> bool {
    left.index1 == right.index1 && left.generation == right.generation
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CreationStage {
    AfterClaim,
    AfterBind,
    AfterPostflight,
    BeforePublish,
    BeforeCommitDisarm,
}

#[cfg(test)]
pub(crate) fn inject_creation_failure(stage: CreationStage) -> Result<()> {
    if CREATION_FAULT.with(|fault| fault.get() == Some(stage)) {
        CREATION_FAULT.with(|fault| fault.set(None));
        return Err(Error::NativeFailure);
    }
    Ok(())
}

#[cfg(test)]
thread_local! {
    static CREATION_FAULT: Cell<Option<CreationStage>> = const { Cell::new(None) };
    static COMPENSATION_MISMATCH: Cell<bool> = const { Cell::new(false) };
    static SHAPE_PARENT_OVERRIDE: Cell<Option<ffi::b3BodyId>> = const { Cell::new(None) };
    static JOINT_ENDPOINTS_OVERRIDE: Cell<Option<(ffi::b3BodyId, ffi::b3BodyId)>> =
        const { Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn force_creation_failure(stage: CreationStage) {
    CREATION_FAULT.with(|fault| fault.set(Some(stage)));
}

#[cfg(test)]
pub(crate) fn force_next_compensation_mismatch() {
    COMPENSATION_MISMATCH.with(|fault| fault.set(true));
}

#[cfg(test)]
pub(crate) fn force_next_shape_parent(body: ffi::b3BodyId) {
    SHAPE_PARENT_OVERRIDE.with(|value| value.set(Some(body)));
}

#[cfg(test)]
pub(crate) fn force_next_joint_endpoints(body_a: ffi::b3BodyId, body_b: ffi::b3BodyId) {
    JOINT_ENDPOINTS_OVERRIDE.with(|value| value.set(Some((body_a, body_b))));
}

pub(crate) fn observed_shape_parent(raw: ffi::b3ShapeId) -> ffi::b3BodyId {
    #[cfg(test)]
    if let Some(body) = SHAPE_PARENT_OVERRIDE.with(Cell::take) {
        return body;
    }
    unsafe { ffi::b3Shape_GetBody(raw) }
}

pub(crate) fn observed_joint_endpoints(raw: ffi::b3JointId) -> (ffi::b3BodyId, ffi::b3BodyId) {
    #[cfg(test)]
    if let Some(endpoints) = JOINT_ENDPOINTS_OVERRIDE.with(Cell::take) {
        return endpoints;
    }
    unsafe { (ffi::b3Joint_GetBodyA(raw), ffi::b3Joint_GetBodyB(raw)) }
}

#[cfg(test)]
pub(crate) fn force_compensation_mismatch() -> bool {
    COMPENSATION_MISMATCH.with(|fault| fault.replace(false))
}
