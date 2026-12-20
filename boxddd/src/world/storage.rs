use super::ShapeResource;
use crate::core::provenance::{ContactEpoch, OwnerToken, ResourceToken, allocate_resource_token};
use crate::error::{Error, HandleKind, Result};
use crate::types::{BodyId, BodyKey, ContactId, ContactKey, JointId, JointKey, ShapeId, ShapeKey};
use boxddd_sys::ffi;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, hash_map::Entry};
use std::hash::Hash;
use std::marker::PhantomData;
use std::sync::{Arc, RwLock};

#[derive(Debug)]
struct CallbackIndexState {
    owner: OwnerToken,
    shapes: HashMap<ShapeKey, ResourceToken>,
}

#[derive(Clone, Debug)]
pub(crate) struct CallbackProvenanceIndex {
    inner: Arc<RwLock<CallbackIndexState>>,
}

impl CallbackProvenanceIndex {
    fn new(owner: OwnerToken) -> Self {
        Self {
            inner: Arc::new(RwLock::new(CallbackIndexState {
                owner,
                shapes: HashMap::new(),
            })),
        }
    }

    fn reserve_shape(&self) -> Result<()> {
        self.write()
            .shapes
            .try_reserve(1)
            .map_err(|_| Error::AllocationFailed)
    }

    fn publish_shape(&self, raw: ffi::b3ShapeId, token: ResourceToken) {
        match self.write().shapes.entry(ShapeKey::from_raw(raw)) {
            Entry::Vacant(entry) => {
                entry.insert(token);
            }
            Entry::Occupied(_) => {
                panic!("bound callback shape identity changed after publication preflight")
            }
        }
    }

    fn can_publish_shape(&self, raw: ffi::b3ShapeId) -> bool {
        !self.read().shapes.contains_key(&ShapeKey::from_raw(raw))
    }

    fn retire_shape(&self, key: ShapeKey) {
        self.write().shapes.remove(&key);
    }

    fn clear(&self) {
        self.write().shapes.clear();
    }

    pub(crate) fn resolve_shape(&self, raw: ffi::b3ShapeId) -> Option<ShapeId> {
        let state = self.read();
        let token = state.shapes.get(&ShapeKey::from_raw(raw)).copied()?;
        Some(ShapeId::from_parts(raw, state.owner, token))
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, CallbackIndexState> {
        self.inner.read().unwrap_or_else(|error| error.into_inner())
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, CallbackIndexState> {
        self.inner
            .write()
            .unwrap_or_else(|error| error.into_inner())
    }
}

#[derive(Debug)]
struct ResourceRegistry<K, S> {
    entries: HashMap<K, ResourceEntry<S>>,
    // Only visit retired keys at step boundaries. A key stays reserved for
    // one complete event window after its native resource has been destroyed.
    pending: Vec<K>,
    visible: Vec<K>,
}
#[derive(Debug)]
struct ResourceEntry<S> {
    token: ResourceToken,
    live: Option<S>,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum IdentityClassification<K> {
    Available(AvailableIdentity<K>),
    Active,
    ObservableRetired,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct AvailableIdentity<K> {
    key: K,
}

impl<K, S> Default for ResourceRegistry<K, S> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            pending: Vec::new(),
            visible: Vec::new(),
        }
    }
}
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Observation<T> {
    Unique(T),
    Ambiguous,
}

fn merge_observation<K, T>(map: &mut HashMap<K, Observation<T>>, key: K, value: T)
where
    K: Copy + Eq + Hash,
    T: Copy + Eq,
{
    match map.entry(key) {
        Entry::Vacant(entry) => {
            entry.insert(Observation::Unique(value));
        }
        Entry::Occupied(mut entry) => match entry.get() {
            Observation::Unique(current) if *current == value => {}
            Observation::Unique(_) => {
                entry.insert(Observation::Ambiguous);
            }
            Observation::Ambiguous => {}
        },
    }
}

impl<K: Copy + Eq + Hash, S> ResourceRegistry<K, S> {
    fn active_count(&self) -> usize {
        self.entries.len() - self.pending.len() - self.visible.len()
    }

    fn reserve<T>(&mut self) -> Result<PendingResource<T>> {
        self.entries
            .try_reserve(1)
            .map_err(|_| Error::AllocationFailed)?;
        // Retirement must not allocate after native destruction.
        let live = self.active_count();
        for keys in [&mut self.pending, &mut self.visible] {
            keys.try_reserve(live + 1)
                .map_err(|_| Error::AllocationFailed)?;
        }
        Ok(PendingResource {
            token: allocate_resource_token()?,
            marker: PhantomData,
        })
    }
    fn classify(&self, key: K) -> IdentityClassification<K> {
        match self.entries.get(&key) {
            None => IdentityClassification::Available(AvailableIdentity { key }),
            Some(entry) if entry.live.is_some() => IdentityClassification::Active,
            Some(_) => IdentityClassification::ObservableRetired,
        }
    }
    fn can_publish(&self, id: &AvailableIdentity<K>) -> bool {
        !self.entries.contains_key(&id.key)
    }
    fn publish<T>(
        &mut self,
        id: AvailableIdentity<K>,
        pending: PendingResource<T>,
        state: S,
    ) -> ResourceToken {
        let Entry::Vacant(entry) = self.entries.entry(id.key) else {
            panic!("duplicate resource identity")
        };
        entry.insert(ResourceEntry {
            token: pending.token,
            live: Some(state),
        });
        pending.token
    }
    fn get(&self, key: K) -> Option<&S> {
        self.entries.get(&key)?.live.as_ref()
    }
    fn get_mut(&mut self, key: K) -> Option<&mut S> {
        self.entries.get_mut(&key)?.live.as_mut()
    }
    fn authorize(&self, key: K, token: ResourceToken, kind: HandleKind) -> Result<()> {
        if self.resolve_active(key, kind)? == token {
            Ok(())
        } else {
            Err(Error::StaleHandle { kind })
        }
    }
    fn resolve_active(&self, key: K, kind: HandleKind) -> Result<ResourceToken> {
        self.entries
            .get(&key)
            .filter(|e| e.live.is_some())
            .map(|e| e.token)
            .ok_or(Error::StaleHandle { kind })
    }
    fn resolve_observed(&self, key: K, kind: HandleKind) -> Result<ResourceToken> {
        self.entries
            .get(&key)
            .map(|e| e.token)
            .ok_or(Error::StaleHandle { kind })
    }
    fn retire(&mut self, key: K) -> Option<S> {
        let state = self.entries.get_mut(&key)?.live.take()?;
        self.pending.push(key);
        Some(state)
    }
    fn rotate_event_window(&mut self) {
        for key in self.visible.drain(..) {
            self.entries.remove(&key);
        }
        std::mem::swap(&mut self.pending, &mut self.visible);
    }
    fn clear(&mut self) {
        self.entries.clear();
        self.pending.clear();
        self.visible.clear();
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct ContactObservation {
    token: ResourceToken,
    epoch: ContactEpoch,
}

#[derive(Debug, Default)]
struct ContactRegistry {
    active: HashMap<ContactKey, ResourceToken>,
    pending: HashMap<ContactKey, Observation<ContactObservation>>,
    visible: HashMap<ContactKey, Observation<ContactObservation>>,
}

impl ContactRegistry {
    fn authorize(&self, key: ContactKey, token: ResourceToken) -> bool {
        self.active
            .get(&key)
            .is_some_and(|current| *current == token)
    }

    fn resolve_current(&mut self, key: ContactKey) -> Result<ResourceToken> {
        if let Some(token) = self.active.get(&key) {
            return Ok(*token);
        }
        self.active
            .try_reserve(1)
            .map_err(|_| Error::AllocationFailed)?;
        let token = allocate_resource_token()?;
        let previous = self.active.insert(key, token);
        debug_assert!(previous.is_none(), "contact published twice");
        Ok(token)
    }

    fn resolve_end(
        &mut self,
        key: ContactKey,
        fallback_epoch: ContactEpoch,
    ) -> Result<ContactObservation> {
        match self.visible.get(&key) {
            Some(Observation::Unique(observation)) => return Ok(*observation),
            Some(Observation::Ambiguous) => {
                return Err(Error::StaleHandle {
                    kind: HandleKind::Contact,
                });
            }
            None => {}
        }

        self.visible
            .try_reserve(1)
            .map_err(|_| Error::AllocationFailed)?;
        let observation = ContactObservation {
            token: allocate_resource_token()?,
            epoch: fallback_epoch,
        };
        merge_observation(&mut self.visible, key, observation);
        Ok(observation)
    }

    fn retire_active(&mut self, epoch: ContactEpoch) {
        for (key, token) in self.active.drain() {
            debug_assert!(
                self.pending.contains_key(&key) || self.pending.len() < self.pending.capacity()
            );
            merge_observation(&mut self.pending, key, ContactObservation { token, epoch });
        }
    }

    fn rotate_event_window(&mut self) {
        self.visible.clear();
        std::mem::swap(&mut self.visible, &mut self.pending);
    }

    fn clear(&mut self) {
        self.active.clear();
        self.pending.clear();
        self.visible.clear();
    }
}

#[derive(Debug)]
pub(crate) struct PendingResource<T> {
    token: ResourceToken,
    marker: PhantomData<fn() -> T>,
}

#[derive(Debug)]
pub(crate) enum BodyResource {}
#[derive(Debug)]
pub(crate) enum ShapeResourceKind {}
#[derive(Debug)]
pub(crate) enum JointResource {}

#[derive(Debug, Default)]
struct BodyRelations {
    shapes: HashSet<ShapeId>,
    joints: HashSet<JointId>,
}

#[derive(Debug)]
struct ShapeState {
    body: BodyId,
    resource: Option<ShapeResource>,
}

#[derive(Debug)]
struct JointState {
    body_a: BodyId,
    body_b: BodyId,
}

#[derive(Debug)]
pub(crate) struct PendingShape {
    resource: PendingResource<ShapeResourceKind>,
    pub(super) body: BodyId,
}

#[derive(Debug)]
pub(crate) struct PendingJoint {
    resource: PendingResource<JointResource>,
    body_a: BodyId,
    body_b: BodyId,
}

#[derive(Debug)]
pub(crate) struct BoundBody {
    raw: ffi::b3BodyId,
    identity: AvailableIdentity<BodyKey>,
    resource: PendingResource<BodyResource>,
}

#[derive(Debug)]
pub(crate) struct BoundShape {
    raw: ffi::b3ShapeId,
    identity: AvailableIdentity<ShapeKey>,
    pending: PendingShape,
}

#[derive(Debug)]
pub(crate) struct BoundJoint {
    raw: ffi::b3JointId,
    identity: AvailableIdentity<JointKey>,
    pending: PendingJoint,
}

#[derive(Debug)]
pub(crate) struct BodyCascade {
    shapes: Vec<ShapeId>,
    joints: Vec<JointId>,
}

#[derive(Debug)]
pub(crate) struct WorldStorage {
    owner: OwnerToken,
    bodies: ResourceRegistry<BodyKey, BodyRelations>,
    shapes: ResourceRegistry<ShapeKey, ShapeState>,
    max_shapes: usize,
    joints: ResourceRegistry<JointKey, JointState>,
    pub(super) dirty_mass_bodies: HashSet<BodyId>,
    pub(super) explicit_mass_bodies: HashSet<BodyId>,
    contacts: RefCell<ContactRegistry>,
    contact_epoch: ContactEpoch,
    visible_contact_epoch: ContactEpoch,
    callback_index: CallbackProvenanceIndex,
}

impl WorldStorage {
    pub(crate) fn new(owner: OwnerToken) -> Self {
        Self {
            owner,
            bodies: ResourceRegistry::default(),
            shapes: ResourceRegistry::default(),
            max_shapes: boxddd_sys::native_abi().max_shapes as usize,
            joints: ResourceRegistry::default(),
            dirty_mass_bodies: HashSet::new(),
            explicit_mass_bodies: HashSet::new(),
            contacts: RefCell::new(ContactRegistry::default()),
            contact_epoch: ContactEpoch::INITIAL,
            visible_contact_epoch: ContactEpoch::INITIAL,
            callback_index: CallbackProvenanceIndex::new(owner),
        }
    }

    pub(super) fn mass_from_shapes(&mut self, id: BodyId) {
        self.dirty_mass_bodies.remove(&id);
        self.explicit_mass_bodies.remove(&id);
    }

    pub(crate) fn callback_index(&self) -> CallbackProvenanceIndex {
        self.callback_index.clone()
    }

    pub(crate) fn reserve_body(&mut self) -> Result<PendingResource<BodyResource>> {
        self.bodies.reserve()
    }

    #[cfg(test)]
    fn set_max_shapes(&mut self, max_shapes: usize) {
        self.max_shapes = max_shapes;
    }

    pub(crate) fn reserve_shape(&mut self, body: BodyId) -> Result<PendingShape> {
        self.authorize_body(body)?;
        if self.shapes.active_count() >= self.max_shapes {
            return Err(Error::AllocationFailed);
        }
        self.callback_index.reserve_shape()?;
        self.bodies
            .get_mut(body.key())
            .ok_or(Error::StaleHandle {
                kind: HandleKind::Body,
            })?
            .shapes
            .try_reserve(1)
            .map_err(|_| Error::AllocationFailed)?;
        Ok(PendingShape {
            resource: self.shapes.reserve()?,
            body,
        })
    }

    pub(crate) fn reserve_joint(&mut self, body_a: BodyId, body_b: BodyId) -> Result<PendingJoint> {
        self.authorize_body(body_a)?;
        self.authorize_body(body_b)?;
        self.bodies
            .get_mut(body_a.key())
            .ok_or(Error::StaleHandle {
                kind: HandleKind::Body,
            })?
            .joints
            .try_reserve(1)
            .map_err(|_| Error::AllocationFailed)?;
        if body_a != body_b {
            self.bodies
                .get_mut(body_b.key())
                .ok_or(Error::StaleHandle {
                    kind: HandleKind::Body,
                })?
                .joints
                .try_reserve(1)
                .map_err(|_| Error::AllocationFailed)?;
        }
        Ok(PendingJoint {
            resource: self.joints.reserve()?,
            body_a,
            body_b,
        })
    }

    pub(crate) fn classify_body(&self, raw: ffi::b3BodyId) -> IdentityClassification<BodyKey> {
        self.bodies.classify(BodyKey::from_raw(raw))
    }

    pub(crate) fn classify_shape(&self, raw: ffi::b3ShapeId) -> IdentityClassification<ShapeKey> {
        self.shapes.classify(ShapeKey::from_raw(raw))
    }

    pub(crate) fn classify_joint(&self, raw: ffi::b3JointId) -> IdentityClassification<JointKey> {
        self.joints.classify(JointKey::from_raw(raw))
    }

    pub(crate) fn bind_body(
        &self,
        raw: ffi::b3BodyId,
        identity: AvailableIdentity<BodyKey>,
        resource: PendingResource<BodyResource>,
    ) -> Result<BoundBody> {
        if identity.key != BodyKey::from_raw(raw) || !self.bodies.can_publish(&identity) {
            return Err(Error::NativeFailure);
        }
        Ok(BoundBody {
            raw,
            identity,
            resource,
        })
    }

    pub(crate) fn validate_shape_binding(
        &self,
        pending: &PendingShape,
        native_body: ffi::b3BodyId,
    ) -> Result<()> {
        let expected_body = self.authorize_body(pending.body)?;
        if !same_body(native_body, expected_body) {
            return Err(Error::NativeFailure);
        }
        Ok(())
    }

    pub(crate) fn bind_shape(
        &self,
        raw: ffi::b3ShapeId,
        identity: AvailableIdentity<ShapeKey>,
        pending: PendingShape,
    ) -> Result<BoundShape> {
        if identity.key != ShapeKey::from_raw(raw)
            || !self.shapes.can_publish(&identity)
            || !self.callback_index.can_publish_shape(raw)
        {
            return Err(Error::NativeFailure);
        }
        let id = ShapeId::from_parts(raw, self.owner, pending.resource.token);
        let Some(relations) = self.bodies.get(pending.body.key()) else {
            return Err(Error::NativeFailure);
        };
        if relations.shapes.contains(&id) {
            return Err(Error::NativeFailure);
        }
        Ok(BoundShape {
            raw,
            identity,
            pending,
        })
    }

    pub(crate) fn validate_joint_binding(
        &self,
        pending: &PendingJoint,
        native_body_a: ffi::b3BodyId,
        native_body_b: ffi::b3BodyId,
    ) -> Result<()> {
        let expected_body_a = self.authorize_body(pending.body_a)?;
        let expected_body_b = self.authorize_body(pending.body_b)?;
        if !same_body(native_body_a, expected_body_a) || !same_body(native_body_b, expected_body_b)
        {
            return Err(Error::NativeFailure);
        }
        Ok(())
    }

    pub(crate) fn bind_joint(
        &self,
        raw: ffi::b3JointId,
        identity: AvailableIdentity<JointKey>,
        pending: PendingJoint,
    ) -> Result<BoundJoint> {
        if identity.key != JointKey::from_raw(raw) || !self.joints.can_publish(&identity) {
            return Err(Error::NativeFailure);
        }
        let id = JointId::from_parts(raw, self.owner, pending.resource.token);
        let Some(relations_a) = self.bodies.get(pending.body_a.key()) else {
            return Err(Error::NativeFailure);
        };
        let Some(relations_b) = self.bodies.get(pending.body_b.key()) else {
            return Err(Error::NativeFailure);
        };
        if relations_a.joints.contains(&id) || relations_b.joints.contains(&id) {
            return Err(Error::NativeFailure);
        }
        Ok(BoundJoint {
            raw,
            identity,
            pending,
        })
    }

    pub(crate) fn publish_body(&mut self, bound: BoundBody) -> BodyId {
        let BoundBody {
            raw,
            identity,
            resource,
        } = bound;
        let token = self
            .bodies
            .publish(identity, resource, BodyRelations::default());
        BodyId::from_parts(raw, self.owner, token)
    }
    pub(crate) fn publish_shape(
        &mut self,
        bound: BoundShape,
        backing: &mut Option<ShapeResource>,
    ) -> ShapeId {
        let BoundShape {
            raw,
            identity,
            pending,
        } = bound;
        let PendingShape { resource, body } = pending;
        let token = resource.token;
        let id = ShapeId::from_parts(raw, self.owner, token);
        self.shapes.publish(
            identity,
            resource,
            ShapeState {
                body,
                resource: backing.take(),
            },
        );
        self.callback_index.publish_shape(raw, token);
        let inserted = self
            .bodies
            .get_mut(body.key())
            .expect("bound shape parent changed after publication preflight")
            .shapes
            .insert(id);
        assert!(inserted, "bound shape relation changed after preflight");
        id
    }

    pub(crate) fn publish_joint(&mut self, bound: BoundJoint) -> JointId {
        let BoundJoint {
            raw,
            identity,
            pending,
        } = bound;
        let PendingJoint {
            resource,
            body_a,
            body_b,
        } = pending;
        let token = resource.token;
        let id = JointId::from_parts(raw, self.owner, token);
        self.joints
            .publish(identity, resource, JointState { body_a, body_b });
        let inserted_a = self
            .bodies
            .get_mut(body_a.key())
            .expect("bound joint body A changed after publication preflight")
            .joints
            .insert(id);
        assert!(inserted_a, "bound joint relation A changed after preflight");
        if body_a != body_b {
            let inserted_b = self
                .bodies
                .get_mut(body_b.key())
                .expect("bound joint body B changed after publication preflight")
                .joints
                .insert(id);
            assert!(inserted_b, "bound joint relation B changed after preflight");
        }
        id
    }

    pub(crate) fn authorize_body(&self, id: BodyId) -> Result<ffi::b3BodyId> {
        self.check_owner(id.owner_token(), HandleKind::Body)?;
        self.bodies
            .authorize(id.key(), id.resource_token(), HandleKind::Body)?;
        Ok(id.into_raw())
    }

    pub(crate) fn authorize_shape(&self, id: ShapeId) -> Result<ffi::b3ShapeId> {
        self.check_owner(id.owner_token(), HandleKind::Shape)?;
        self.shapes
            .authorize(id.key(), id.resource_token(), HandleKind::Shape)?;
        Ok(id.into_raw())
    }

    pub(crate) fn authorize_joint(&self, id: JointId) -> Result<ffi::b3JointId> {
        self.check_owner(id.owner_token(), HandleKind::Joint)?;
        self.joints
            .authorize(id.key(), id.resource_token(), HandleKind::Joint)?;
        Ok(id.into_raw())
    }

    pub(crate) fn authorize_contact(&self, id: ContactId) -> Result<ffi::b3ContactId> {
        self.check_owner(id.owner_token(), HandleKind::Contact)?;
        if id.epoch() != self.contact_epoch {
            return Err(Error::StaleHandle {
                kind: HandleKind::Contact,
            });
        }
        if !self
            .contacts
            .borrow()
            .authorize(ContactKey::from_raw(id.into_raw()), id.resource_token())
        {
            return Err(Error::StaleHandle {
                kind: HandleKind::Contact,
            });
        }
        Ok(id.into_raw())
    }

    pub(crate) fn resolve_body(&self, raw: ffi::b3BodyId) -> Result<BodyId> {
        let token = self
            .bodies
            .resolve_active(BodyKey::from_raw(raw), HandleKind::Body)?;
        Ok(BodyId::from_parts(raw, self.owner, token))
    }

    pub(crate) fn resolve_observed_body(&self, raw: ffi::b3BodyId) -> Result<BodyId> {
        let token = self
            .bodies
            .resolve_observed(BodyKey::from_raw(raw), HandleKind::Body)?;
        Ok(BodyId::from_parts(raw, self.owner, token))
    }

    pub(crate) fn resolve_shape(&self, raw: ffi::b3ShapeId) -> Result<ShapeId> {
        let token = self
            .shapes
            .resolve_active(ShapeKey::from_raw(raw), HandleKind::Shape)?;
        Ok(ShapeId::from_parts(raw, self.owner, token))
    }

    pub(crate) fn resolve_observed_shape(&self, raw: ffi::b3ShapeId) -> Result<ShapeId> {
        let token = self
            .shapes
            .resolve_observed(ShapeKey::from_raw(raw), HandleKind::Shape)?;
        Ok(ShapeId::from_parts(raw, self.owner, token))
    }

    pub(crate) fn resolve_joint(&self, raw: ffi::b3JointId) -> Result<JointId> {
        let token = self
            .joints
            .resolve_active(JointKey::from_raw(raw), HandleKind::Joint)?;
        Ok(JointId::from_parts(raw, self.owner, token))
    }

    pub(crate) fn resolve_observed_joint(&self, raw: ffi::b3JointId) -> Result<JointId> {
        let token = self
            .joints
            .resolve_observed(JointKey::from_raw(raw), HandleKind::Joint)?;
        Ok(JointId::from_parts(raw, self.owner, token))
    }

    pub(crate) fn resolve_contact(&self, raw: ffi::b3ContactId) -> Result<ContactId> {
        let token = self
            .contacts
            .borrow_mut()
            .resolve_current(ContactKey::from_raw(raw))?;
        Ok(ContactId::from_parts(
            raw,
            self.owner,
            token,
            self.contact_epoch,
        ))
    }

    pub(crate) fn resolve_contact_end(&self, raw: ffi::b3ContactId) -> Result<ContactId> {
        let observation = self
            .contacts
            .borrow_mut()
            .resolve_end(ContactKey::from_raw(raw), self.visible_contact_epoch)?;
        Ok(ContactId::from_parts(
            raw,
            self.owner,
            observation.token,
            observation.epoch,
        ))
    }

    pub(crate) fn prepare_body_cascade(&self, id: BodyId) -> Result<BodyCascade> {
        let shapes = self.body_shapes(id)?;
        let relations = self.bodies.get(id.key()).ok_or(Error::StaleHandle {
            kind: HandleKind::Body,
        })?;
        let mut joints = Vec::new();
        joints
            .try_reserve(relations.joints.len())
            .map_err(|_| Error::AllocationFailed)?;
        joints.extend(relations.joints.iter().copied());
        Ok(BodyCascade { shapes, joints })
    }

    pub(super) fn attached_shapes(
        &self,
        id: BodyId,
    ) -> Result<impl ExactSizeIterator<Item = ShapeId> + '_> {
        self.authorize_body(id)?;
        let relations = self.bodies.get(id.key()).ok_or(Error::StaleHandle {
            kind: HandleKind::Body,
        })?;
        Ok(relations.shapes.iter().copied())
    }

    pub(crate) fn body_shapes(&self, id: BodyId) -> Result<Vec<ShapeId>> {
        let attached = self.attached_shapes(id)?;
        let mut shapes = Vec::new();
        shapes
            .try_reserve(attached.len())
            .map_err(|_| Error::AllocationFailed)?;
        shapes.extend(attached);
        Ok(shapes)
    }

    pub(crate) fn finish_body_cascade(&mut self, id: BodyId, cascade: BodyCascade) {
        for shape in cascade.shapes {
            self.retire_shape(shape);
        }
        for joint in cascade.joints {
            self.retire_joint(joint);
        }
        self.mass_from_shapes(id);
        self.bodies.retire(id.key());
    }

    pub(crate) fn retire_shape(&mut self, id: ShapeId) -> Option<ShapeResource> {
        let state = self.shapes.retire(id.key());
        if let Some(state) = state.as_ref()
            && let Some(body) = self.bodies.get_mut(state.body.key())
        {
            body.shapes.remove(&id);
        }

        self.callback_index.retire_shape(id.key());
        state.and_then(|state| state.resource)
    }

    pub(crate) fn retire_joint(&mut self, id: JointId) {
        let state = self.joints.retire(id.key());
        if let Some(state) = state.as_ref() {
            if let Some(body) = self.bodies.get_mut(state.body_a.key()) {
                body.joints.remove(&id);
            }
            if state.body_a != state.body_b
                && let Some(body) = self.bodies.get_mut(state.body_b.key())
            {
                body.joints.remove(&id);
            }
        }
    }

    pub(crate) fn shape_resource(&self, id: ShapeId) -> Option<&ShapeResource> {
        self.shapes.get(id.key())?.resource.as_ref()
    }

    pub(crate) fn replace_shape_resource(
        &mut self,
        id: ShapeId,
        resource: ShapeResource,
    ) -> Option<ShapeResource> {
        self.shapes
            .get_mut(id.key())
            .expect("shape was authorized before resource replacement")
            .resource
            .replace(resource)
    }

    pub(crate) fn clear_shape_resource(&mut self, id: ShapeId) -> Option<ShapeResource> {
        self.shapes
            .get_mut(id.key())
            .expect("shape was authorized before resource replacement")
            .resource
            .take()
    }

    #[cfg(test)]
    pub(crate) fn shape_resource_count(&self) -> usize {
        self.shapes
            .entries
            .values()
            .filter_map(|e| e.live.as_ref())
            .filter(|state| state.resource.is_some())
            .count()
    }

    pub(crate) fn finish_drop(&mut self) {
        self.callback_index.clear();
        self.joints.clear();
        self.shapes.clear();
        self.dirty_mass_bodies.clear();
        self.explicit_mass_bodies.clear();
        self.bodies.clear();
        self.contacts.get_mut().clear();
    }

    pub(crate) fn prepare_contact_turnover(&self) -> Result<ContactEpoch> {
        let mut contacts = self.contacts.borrow_mut();
        let active = contacts.active.len();
        contacts
            .pending
            .try_reserve(active)
            .map_err(|_| Error::AllocationFailed)?;
        self.contact_epoch.next()
    }

    pub(crate) fn finish_contact_turnover(&mut self, next: ContactEpoch) {
        self.contacts.get_mut().retire_active(self.contact_epoch);
        self.contact_epoch = next;
    }

    pub(crate) fn finish_step(&mut self, next: ContactEpoch) {
        let visible_contact_epoch = self.contact_epoch;
        let contacts = self.contacts.get_mut();
        contacts.retire_active(visible_contact_epoch);
        contacts.rotate_event_window();
        self.bodies.rotate_event_window();
        self.shapes.rotate_event_window();
        self.joints.rotate_event_window();
        self.visible_contact_epoch = visible_contact_epoch;
        self.contact_epoch = next;
    }

    fn check_owner(&self, owner: OwnerToken, kind: HandleKind) -> Result<()> {
        if owner == self.owner {
            Ok(())
        } else {
            Err(Error::ForeignHandle { kind })
        }
    }
}

fn same_body(left: ffi::b3BodyId, right: ffi::b3BodyId) -> bool {
    BodyKey::from_raw(left) == BodyKey::from_raw(right)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::provenance::allocate_owner_token;

    fn body_raw() -> ffi::b3BodyId {
        ffi::b3BodyId {
            index1: 1,
            world0: 0,
            generation: 7,
        }
    }

    fn contact_raw() -> ffi::b3ContactId {
        ffi::b3ContactId {
            index1: 1,
            world0: 0,
            padding: 0,
            generation: 11,
        }
    }

    fn shape_raw() -> ffi::b3ShapeId {
        ffi::b3ShapeId {
            index1: 2,
            world0: 0,
            generation: 9,
        }
    }

    fn joint_raw() -> ffi::b3JointId {
        ffi::b3JointId {
            index1: 3,
            world0: 0,
            generation: 13,
        }
    }

    fn second_body_raw() -> ffi::b3BodyId {
        ffi::b3BodyId {
            index1: 4,
            world0: 0,
            generation: 17,
        }
    }

    fn publish_body(storage: &mut WorldStorage, raw: ffi::b3BodyId) -> BodyId {
        let pending = storage.reserve_body().unwrap();
        let IdentityClassification::Available(identity) = storage.classify_body(raw) else {
            panic!("test body identity is not available");
        };
        let bound = storage.bind_body(raw, identity, pending).unwrap();
        storage.publish_body(bound)
    }

    fn publish_shape(storage: &mut WorldStorage, raw: ffi::b3ShapeId, body: BodyId) -> ShapeId {
        let pending = storage.reserve_shape(body).unwrap();
        let IdentityClassification::Available(identity) = storage.classify_shape(raw) else {
            panic!("test shape identity is not available");
        };
        let bound = storage.bind_shape(raw, identity, pending).unwrap();
        storage.publish_shape(bound, &mut None)
    }

    fn publish_joint(
        storage: &mut WorldStorage,
        raw: ffi::b3JointId,
        body_a: BodyId,
        body_b: BodyId,
    ) -> JointId {
        let pending = storage.reserve_joint(body_a, body_b).unwrap();
        let IdentityClassification::Available(identity) = storage.classify_joint(raw) else {
            panic!("test joint identity is not available");
        };
        let bound = storage.bind_joint(raw, identity, pending).unwrap();
        storage.publish_joint(bound)
    }

    #[test]
    fn bound_publication_requires_typed_witnesses() {
        let _: fn(&mut WorldStorage, BoundBody) -> BodyId = WorldStorage::publish_body;
        let _: fn(&mut WorldStorage, BoundJoint) -> JointId = WorldStorage::publish_joint;
        let _: fn(&mut WorldStorage, BoundShape, &mut Option<ShapeResource>) -> ShapeId =
            WorldStorage::publish_shape;
    }

    #[test]
    fn shape_capacity_counts_only_live_shapes() {
        let mut storage = WorldStorage::new(allocate_owner_token().unwrap());
        storage.set_max_shapes(2);
        let body = publish_body(&mut storage, body_raw());
        let first = publish_shape(&mut storage, shape_raw(), body);
        let mut raw = shape_raw();
        raw.index1 += 1;
        publish_shape(&mut storage, raw, body);
        assert!(matches!(
            storage.reserve_shape(body),
            Err(Error::AllocationFailed)
        ));
        storage.retire_shape(first);
        raw.index1 += 1;
        publish_shape(&mut storage, raw, body);
        assert_eq!(storage.shapes.active_count(), 2);
    }

    #[test]
    fn binding_rejects_wrong_shape_parent_and_swapped_joint_endpoints() {
        let mut storage = WorldStorage::new(allocate_owner_token().unwrap());
        let body_a = publish_body(&mut storage, body_raw());
        let body_b = publish_body(&mut storage, second_body_raw());

        let pending_shape = storage.reserve_shape(body_a).unwrap();
        assert_eq!(
            storage.validate_shape_binding(&pending_shape, second_body_raw()),
            Err(Error::NativeFailure)
        );

        let pending_joint = storage.reserve_joint(body_a, body_b).unwrap();
        assert_eq!(
            storage.validate_joint_binding(&pending_joint, second_body_raw(), body_raw()),
            Err(Error::NativeFailure)
        );
        assert_eq!(
            storage.validate_joint_binding(&pending_joint, body_raw(), second_body_raw()),
            Ok(())
        );
    }

    #[test]
    fn identical_native_bits_do_not_revive_retired_resource_tokens() {
        let mut storage = WorldStorage::new(allocate_owner_token().unwrap());
        let old = publish_body(&mut storage, body_raw());
        let cascade = storage.prepare_body_cascade(old).unwrap();
        storage.finish_body_cascade(old, cascade);
        assert!(matches!(
            storage.classify_body(body_raw()),
            IdentityClassification::ObservableRetired
        ));
        let next = storage.prepare_contact_turnover().unwrap();
        storage.finish_step(next);
        let next = storage.prepare_contact_turnover().unwrap();
        storage.finish_step(next);
        let replacement = publish_body(&mut storage, body_raw());

        assert_ne!(old, replacement);
        assert!(matches!(
            storage.authorize_body(old),
            Err(Error::StaleHandle {
                kind: HandleKind::Body
            })
        ));
        let replacement_raw = storage.authorize_body(replacement).unwrap();
        assert_eq!(replacement_raw.index1, body_raw().index1);
        assert_eq!(replacement_raw.world0, body_raw().world0);
        assert_eq!(replacement_raw.generation, body_raw().generation);
    }

    #[test]
    fn retired_resource_provenance_is_visible_for_one_completed_step() {
        let mut storage = WorldStorage::new(allocate_owner_token().unwrap());
        let body = publish_body(&mut storage, body_raw());
        let cascade = storage.prepare_body_cascade(body).unwrap();
        storage.finish_body_cascade(body, cascade);

        assert_eq!(storage.resolve_observed_body(body_raw()).unwrap(), body);

        let next = storage.prepare_contact_turnover().unwrap();
        storage.finish_step(next);
        assert_eq!(storage.resolve_observed_body(body_raw()).unwrap(), body);

        let next = storage.prepare_contact_turnover().unwrap();
        storage.finish_step(next);
        assert!(matches!(
            storage.resolve_observed_body(body_raw()),
            Err(Error::StaleHandle {
                kind: HandleKind::Body
            })
        ));
    }

    #[test]
    fn observable_retired_key_blocks_publication_until_the_event_window_expires() {
        let mut storage = WorldStorage::new(allocate_owner_token().unwrap());
        let old = publish_body(&mut storage, body_raw());
        let cascade = storage.prepare_body_cascade(old).unwrap();
        storage.finish_body_cascade(old, cascade);

        assert!(matches!(
            storage.classify_body(body_raw()),
            IdentityClassification::ObservableRetired
        ));
        assert_eq!(storage.resolve_observed_body(body_raw()).unwrap(), old);

        let next = storage.prepare_contact_turnover().unwrap();
        storage.finish_step(next);
        assert!(matches!(
            storage.classify_body(body_raw()),
            IdentityClassification::ObservableRetired
        ));
        assert_eq!(storage.resolve_observed_body(body_raw()).unwrap(), old);

        let next = storage.prepare_contact_turnover().unwrap();
        storage.finish_step(next);
        assert!(matches!(
            storage.classify_body(body_raw()),
            IdentityClassification::Available(_)
        ));
        let replacement = publish_body(&mut storage, body_raw());
        assert_ne!(old, replacement);
        assert_eq!(
            storage.resolve_observed_body(body_raw()).unwrap(),
            replacement
        );
    }

    #[test]
    fn identical_native_bits_from_another_owner_are_foreign() {
        let mut first = WorldStorage::new(allocate_owner_token().unwrap());
        let mut second = WorldStorage::new(allocate_owner_token().unwrap());
        let body = publish_body(&mut first, body_raw());
        let _other = publish_body(&mut second, body_raw());

        assert!(matches!(
            second.authorize_body(body),
            Err(Error::ForeignHandle {
                kind: HandleKind::Body
            })
        ));
    }

    #[test]
    fn contact_epoch_turnover_rejects_identical_native_bits() {
        let mut storage = WorldStorage::new(allocate_owner_token().unwrap());
        let old = storage.resolve_contact(contact_raw()).unwrap();
        let next = storage.prepare_contact_turnover().unwrap();
        storage.finish_contact_turnover(next);
        let replacement = storage.resolve_contact(contact_raw()).unwrap();

        assert_ne!(old, replacement);
        assert!(matches!(
            storage.authorize_contact(old),
            Err(Error::StaleHandle {
                kind: HandleKind::Contact
            })
        ));
        let replacement_raw = storage.authorize_contact(replacement).unwrap();
        assert_eq!(replacement_raw.index1, contact_raw().index1);
        assert_eq!(replacement_raw.world0, contact_raw().world0);
        assert_eq!(replacement_raw.generation, contact_raw().generation);
    }

    #[test]
    fn contact_end_resolution_preserves_the_retired_identity() {
        let mut storage = WorldStorage::new(allocate_owner_token().unwrap());
        let old = storage.resolve_contact(contact_raw()).unwrap();
        let next = storage.prepare_contact_turnover().unwrap();
        storage.finish_contact_turnover(next);
        assert!(matches!(
            storage.authorize_contact(old),
            Err(Error::StaleHandle {
                kind: HandleKind::Contact
            })
        ));

        let next = storage.prepare_contact_turnover().unwrap();
        storage.finish_step(next);
        let end = storage.resolve_contact_end(contact_raw()).unwrap();
        let repeated = storage.resolve_contact_end(contact_raw()).unwrap();

        assert_eq!(end, old);
        assert_eq!(repeated, old);
        assert!(matches!(
            storage.authorize_contact(end),
            Err(Error::StaleHandle {
                kind: HandleKind::Contact
            })
        ));

        let current = storage.resolve_contact(contact_raw()).unwrap();
        assert_ne!(current, end);
        assert!(storage.authorize_contact(current).is_ok());
    }

    #[test]
    fn unobserved_contact_end_is_retired_without_becoming_active() {
        let mut storage = WorldStorage::new(allocate_owner_token().unwrap());
        let next = storage.prepare_contact_turnover().unwrap();
        storage.finish_step(next);

        let end = storage.resolve_contact_end(contact_raw()).unwrap();
        assert_eq!(storage.resolve_contact_end(contact_raw()).unwrap(), end);
        assert!(matches!(
            storage.authorize_contact(end),
            Err(Error::StaleHandle {
                kind: HandleKind::Contact
            })
        ));

        let current = storage.resolve_contact(contact_raw()).unwrap();
        assert_ne!(current, end);
        assert!(storage.authorize_contact(current).is_ok());
    }

    #[test]
    fn ambiguous_contact_turnovers_fail_closed_for_end_events() {
        let mut storage = WorldStorage::new(allocate_owner_token().unwrap());
        let first = storage.resolve_contact(contact_raw()).unwrap();
        let next = storage.prepare_contact_turnover().unwrap();
        storage.finish_contact_turnover(next);
        let second = storage.resolve_contact(contact_raw()).unwrap();
        assert_ne!(first, second);
        let next = storage.prepare_contact_turnover().unwrap();
        storage.finish_contact_turnover(next);

        let next = storage.prepare_contact_turnover().unwrap();
        storage.finish_step(next);
        assert!(matches!(
            storage.resolve_contact_end(contact_raw()),
            Err(Error::StaleHandle {
                kind: HandleKind::Contact
            })
        ));
    }

    #[test]
    fn body_cascade_closes_shape_and_both_joint_edges() {
        let mut storage = WorldStorage::new(allocate_owner_token().unwrap());
        let body_a = publish_body(&mut storage, body_raw());
        let mut second_raw = body_raw();
        second_raw.index1 = 2;
        let body_b = publish_body(&mut storage, second_raw);
        let shape = publish_shape(&mut storage, shape_raw(), body_a);
        let joint = publish_joint(&mut storage, joint_raw(), body_a, body_b);

        let body_b_before = storage.prepare_body_cascade(body_b).unwrap();
        assert_eq!(body_b_before.joints, vec![joint]);
        let cascade = storage.prepare_body_cascade(body_a).unwrap();
        assert_eq!(cascade.shapes, vec![shape]);
        assert_eq!(cascade.joints, vec![joint]);
        storage.finish_body_cascade(body_a, cascade);

        assert!(matches!(
            storage.authorize_body(body_a),
            Err(Error::StaleHandle {
                kind: HandleKind::Body
            })
        ));
        assert!(matches!(
            storage.authorize_shape(shape),
            Err(Error::StaleHandle {
                kind: HandleKind::Shape
            })
        ));
        assert!(matches!(
            storage.authorize_joint(joint),
            Err(Error::StaleHandle {
                kind: HandleKind::Joint
            })
        ));
        let body_b_after = storage.prepare_body_cascade(body_b).unwrap();
        assert!(body_b_after.joints.is_empty());
    }

    #[test]
    fn discarded_staging_does_not_publish_graph_membership() {
        let mut storage = WorldStorage::new(allocate_owner_token().unwrap());
        let body = publish_body(&mut storage, body_raw());

        let _ = storage.reserve_shape(body).unwrap();
        let mut second_raw = body_raw();
        second_raw.index1 = 2;
        let body_b = publish_body(&mut storage, second_raw);
        let _ = storage.reserve_joint(body, body_b).unwrap();

        let body_relations = storage.prepare_body_cascade(body).unwrap();
        assert!(body_relations.shapes.is_empty());
        assert!(body_relations.joints.is_empty());
        let body_b_relations = storage.prepare_body_cascade(body_b).unwrap();
        assert!(body_b_relations.joints.is_empty());
    }

    #[test]
    fn current_epoch_contact_resolution_needs_no_publication_step() {
        let storage = WorldStorage::new(allocate_owner_token().unwrap());
        let contact = storage.resolve_contact(contact_raw()).unwrap();
        let repeated = storage.resolve_contact(contact_raw()).unwrap();

        assert!(storage.authorize_contact(contact).is_ok());
        assert_eq!(contact, repeated);
    }

    #[test]
    fn contact_resource_token_rejects_same_epoch_identical_bits_after_reconciliation() {
        let mut storage = WorldStorage::new(allocate_owner_token().unwrap());
        let old = storage.resolve_contact(contact_raw()).unwrap();
        storage.contacts.get_mut().clear();
        let replacement = storage.resolve_contact(contact_raw()).unwrap();

        assert_ne!(old, replacement);
        assert!(matches!(
            storage.authorize_contact(old),
            Err(Error::StaleHandle {
                kind: HandleKind::Contact
            })
        ));
        assert!(storage.authorize_contact(replacement).is_ok());
    }
}
