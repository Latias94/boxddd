use crate::collision::{BoxCastInput, RayCastInput};
use crate::core::{
    callback_state,
    foundation::{Foundation, OrdinaryLease},
    provenance::{OwnerToken, ResourceToken, allocate_owner_token, allocate_resource_token},
    validation,
};
use crate::error::{Error, HandleKind, InvalidValueReason, Result};
use crate::query::TreeStats;
use crate::types::Aabb;
#[cfg(test)]
use crate::types::Vec3;
use crate::world::creation_transaction::{CreationGuard, CreationPhase};
#[cfg(test)]
use crate::world::creation_transaction::{
    CreationStage, force_compensation_mismatch, inject_creation_failure,
};
use boxddd_sys::ffi;
use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;
use std::rc::Rc;

mod query;

#[derive(Copy, Clone, PartialEq, Eq, Hash)]
/// Stable handle for a proxy stored in a [`DynamicTree`].
///
/// This is an opaque, inert value. Its private owner and resource tokens prevent both cross-tree
/// use and reuse of a native proxy slot after destruction.
pub struct DynamicTreeProxyId {
    index: i32,
    owner: OwnerToken,
    resource: ResourceToken,
}

impl DynamicTreeProxyId {
    #[inline]
    const fn new(index: i32, owner: OwnerToken, resource: ResourceToken) -> Self {
        Self {
            index,
            owner,
            resource,
        }
    }

    #[inline]
    const fn into_raw(self) -> i32 {
        self.index
    }
}

impl fmt::Debug for DynamicTreeProxyId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("DynamicTreeProxyId(..)")
    }
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Copy, Clone, Debug, PartialEq)]
/// Snapshot of a proxy tracked by a [`DynamicTree`].
pub struct DynamicTreeProxy {
    /// Current axis-aligned bounds for the proxy.
    pub aabb: Aabb,
    /// Category bits used by query and cast filters.
    pub category_bits: u64,
    /// Caller-owned payload returned by query and cast callbacks.
    pub user_data: u64,
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
/// Category filter used by dynamic tree queries and casts.
pub struct DynamicTreeFilter {
    /// Category bit mask to test against candidate proxies.
    pub mask_bits: u64,
    /// When true, every bit in `mask_bits` must be present on the proxy category.
    pub require_all_bits: bool,
}

impl DynamicTreeFilter {
    /// Creates a filter that accepts proxies sharing any bit in `mask_bits`.
    #[inline]
    pub const fn new(mask_bits: u64) -> Self {
        Self {
            mask_bits,
            require_all_bits: false,
        }
    }

    /// Sets whether matching requires all mask bits instead of any shared bit.
    #[inline]
    pub const fn require_all_bits(mut self, require_all_bits: bool) -> Self {
        self.require_all_bits = require_all_bits;
        self
    }
}

impl Default for DynamicTreeFilter {
    fn default() -> Self {
        Self {
            mask_bits: u64::MAX,
            require_all_bits: false,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
/// Result item produced by an AABB query.
pub struct DynamicTreeHit {
    /// Proxy that matched the query.
    pub proxy_id: DynamicTreeProxyId,
    /// Caller-owned payload stored on the proxy.
    pub user_data: u64,
}

#[derive(Copy, Clone, Debug, PartialEq)]
/// Candidate passed to a closest-point query callback.
pub struct DynamicTreeClosestHit {
    /// Current squared distance bound reported by Box3D for this candidate.
    pub min_distance_squared: f32,
    /// Proxy being visited.
    pub proxy_id: DynamicTreeProxyId,
    /// Caller-owned payload stored on the proxy.
    pub user_data: u64,
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Copy, Clone, Debug, PartialEq)]
/// Summary returned by a closest-point query.
pub struct DynamicTreeClosestResult {
    /// Traversal statistics reported by Box3D.
    pub stats: TreeStats,
    /// Final squared distance bound after all callback updates.
    pub min_distance_squared: f32,
}

#[derive(Copy, Clone, Debug, PartialEq)]
/// Candidate passed to a dynamic-tree ray-cast callback.
pub struct DynamicTreeRayCastHit {
    /// Ray input clipped to the current candidate interval.
    pub input: RayCastInput,
    /// Proxy being visited.
    pub proxy_id: DynamicTreeProxyId,
    /// Caller-owned payload stored on the proxy.
    pub user_data: u64,
}

#[derive(Copy, Clone, Debug, PartialEq)]
/// Candidate passed to a dynamic-tree box-cast callback.
pub struct DynamicTreeBoxCastHit {
    /// Box-cast input clipped to the current candidate interval.
    pub input: BoxCastInput,
    /// Proxy being visited.
    pub proxy_id: DynamicTreeProxyId,
    /// Caller-owned payload stored on the proxy.
    pub user_data: u64,
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Copy, Clone, Debug, PartialEq)]
/// Callback control value for dynamic-tree ray and box casts.
pub enum DynamicTreeCastControl {
    /// Continue traversal without changing the current maximum fraction.
    Continue,
    /// Clip future traversal to the supplied fraction.
    /// `Clip(0.0)` stops traversal immediately, just like [`Self::Terminate`].
    ///
    /// The fraction must be finite and within the current cast interval. An
    /// invalid clip fraction makes the visit method return
    /// [`Error::InvalidValue`].
    Clip(f32),
    /// Skip the current hit while continuing traversal.
    Skip,
    /// Stop traversal immediately.
    Terminate,
}

impl DynamicTreeCastControl {
    fn into_raw(self, max_fraction: f32) -> Result<f32> {
        match self {
            // Native zero terminates even when the cast started at zero length.
            Self::Continue if max_fraction == 0.0 => Ok(-1.0),
            Self::Continue => Ok(max_fraction),
            Self::Clip(fraction) => {
                validation::finite("dynamic_tree.cast.clip_fraction", fraction)?;
                if (0.0..=max_fraction).contains(&fraction) {
                    Ok(fraction)
                } else {
                    Err(validation::invalid(
                        "dynamic_tree.cast.clip_fraction",
                        InvalidValueReason::OutOfRange,
                    ))
                }
            }
            Self::Skip => Ok(-1.0),
            Self::Terminate => Ok(0.0),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct ProxyEntry {
    resource: ResourceToken,
    proxy: DynamicTreeProxy,
}

/// Standalone Box3D dynamic AABB tree.
///
/// `DynamicTree` owns the native tree and releases it on drop. It is intentionally neither `Send`
/// nor `Sync` because callbacks enter Rust through raw context pointers and each tree requires
/// exclusive owner-thread access.
pub struct DynamicTree {
    inner: Option<DynamicTreeInner>,
}

struct DynamicTreeInner {
    raw: ffi::b3DynamicTree,
    owner: OwnerToken,
    proxies: HashMap<i32, ProxyEntry>,
    poisoned: Cell<bool>,
    _foundation_lease: OrdinaryLease,
    _not_send_sync: PhantomData<Rc<()>>,
}

fn check_tree_storage(nodes: usize, proxies: usize) -> Result<()> {
    const CONTEXT: &str = "dynamic_tree.proxy_capacity";
    // The spare rebuild array uses the same capacity as nodes. Rebuild scratch
    // holds at most 1.5 entries per proxy, below the two nodes per proxy here.
    crate::shapes::allocation(CONTEXT, nodes, validation::native_abi().tree_node_size)?;
    crate::shapes::allocation(CONTEXT, nodes, size_of::<i32>())?;
    crate::shapes::allocation(CONTEXT, proxies, size_of::<ffi::b3TreeProxy>())?;
    Ok(())
}

fn check_insert_capacity(tree: &ffi::b3DynamicTree) -> Result<()> {
    // b3AllocatePair and b3AllocateProxy grow independently. A recycled pair
    // never advances nodeEnd, and only the node pool rounds up to even.
    let mut nodes = tree.nodeCapacity as usize;
    let mut proxies = tree.proxyCapacity as usize;
    if tree.pairFreeList < 0 && tree.nodeEnd as usize + 2 > nodes {
        nodes = (nodes + nodes / 2).next_multiple_of(2);
    }
    if tree.proxyFreeList < 0 {
        proxies += (proxies / 2).max(1);
    }
    if nodes != tree.nodeCapacity as usize || proxies != tree.proxyCapacity as usize {
        check_tree_storage(nodes, proxies)?;
    }
    Ok(())
}

// A depth-first walk can have one pending sibling per level plus the
// current node. Leave room for the native two-child pushes and edits.
fn check_traversal(tree: &ffi::b3DynamicTree) -> Result<i32> {
    let height = unsafe { ffi::b3DynamicTree_GetHeight(tree) };
    let remaining = validation::native_abi().tree_stack_size as i32 - height;
    if remaining <= 2 {
        return Err(Error::NativeFailure);
    }
    Ok(remaining)
}

fn prepare_tree_edit(tree: &mut ffi::b3DynamicTree) -> Result<()> {
    if check_traversal(tree)? <= 4 {
        unsafe { ffi::b3DynamicTree_Rebuild(tree, true) };
        if check_traversal(tree)? <= 4 {
            return Err(Error::NativeFailure);
        }
    }
    Ok(())
}

impl DynamicTree {
    /// Creates an empty dynamic tree.
    pub fn new() -> Result<Self> {
        Self::with_capacity(0)
    }

    /// Creates an empty dynamic tree with an initial proxy capacity hint.
    pub fn with_capacity(proxy_capacity: usize) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        const CONTEXT: &str = "dynamic_tree.proxy_capacity";
        let proxy_capacity = validation::count_i32(CONTEXT, proxy_capacity)?;
        validation::tree_capacity(CONTEXT, proxy_capacity)?;
        let capacity = proxy_capacity.max(16) as usize;
        check_tree_storage(2 * capacity, capacity)?;
        let foundation_lease = Foundation::get()?.acquire_ordinary()?;
        let owner = allocate_owner_token()?;
        let raw = unsafe { ffi::b3DynamicTree_Create(proxy_capacity) };
        if raw.nodes.is_null() {
            return Err(Error::NativeFailure);
        }
        Ok(Self {
            inner: Some(DynamicTreeInner {
                raw,
                owner,
                proxies: HashMap::new(),
                poisoned: Cell::new(false),
                _foundation_lease: foundation_lease,
                _not_send_sync: PhantomData,
            }),
        })
    }

    /// Inserts a proxy with default category bits and caller-owned `user_data`.
    pub fn create_proxy(&mut self, aabb: Aabb, user_data: u64) -> Result<DynamicTreeProxyId> {
        self.create_proxy_with_category_bits(aabb, u64::MAX, user_data)
    }

    /// Inserts a proxy with explicit category bits and caller-owned `user_data`.
    pub fn create_proxy_with_category_bits(
        &mut self,
        aabb: Aabb,
        category_bits: u64,
        user_data: u64,
    ) -> Result<DynamicTreeProxyId> {
        callback_state::check_not_in_callback()?;
        self.check_owner_healthy()?;
        let aabb = aabb.validate_proxy()?;
        self.inner_mut()
            .proxies
            .try_reserve(1)
            .map_err(|_| Error::AllocationFailed)?;
        let resource = allocate_resource_token()?;
        let entry = ProxyEntry {
            resource,
            proxy: DynamicTreeProxy {
                aabb,
                category_bits,
                user_data,
            },
        };
        let _call = self.enter_call()?;
        let DynamicTreeInner {
            raw,
            owner,
            proxies,
            poisoned,
            ..
        } = self.inner_mut();
        let baseline_proxy_count = unsafe { ffi::b3DynamicTree_GetProxyCount(raw) };
        if baseline_proxy_count < 0 || baseline_proxy_count as usize != proxies.len() {
            poisoned.set(true);
            return Err(Error::OwnerPoisoned);
        }

        check_insert_capacity(raw)?;
        prepare_tree_edit(raw)?;
        let proxy_id = unsafe {
            ffi::b3DynamicTree_CreateProxy(raw, aabb.into_raw(), category_bits, user_data)
        };
        let observed_proxy_count = unsafe { ffi::b3DynamicTree_GetProxyCount(raw) };
        if proxy_id < 0 {
            if observed_proxy_count == baseline_proxy_count {
                return Err(Error::ObjectIdentityExhausted);
            }
            poisoned.set(true);
            return Err(Error::OwnerPoisoned);
        }
        if proxies.contains_key(&proxy_id) {
            poisoned.set(true);
            return Err(Error::OwnerPoisoned);
        }
        if !proxy_identity_is_compensable(raw, proxy_id) {
            if observed_proxy_count == baseline_proxy_count {
                return Err(Error::ObjectIdentityExhausted);
            }
            poisoned.set(true);
            return Err(Error::OwnerPoisoned);
        }
        if baseline_proxy_count.checked_add(1) != Some(observed_proxy_count) {
            poisoned.set(true);
            return Err(Error::OwnerPoisoned);
        }

        let mut candidate = CreationGuard::new(
            (raw, proxy_id, baseline_proxy_count, poisoned),
            |(tree, id, count, poison), phase| {
                unsafe { ffi::b3DynamicTree_DestroyProxy(*tree, *id) };
                #[cfg(test)]
                if force_compensation_mismatch() {
                    poison.set(true);
                }
                if phase == CreationPhase::Publishing
                    || !proxy_compensation_is_verified(tree, *id, *count)
                {
                    poison.set(true);
                }
            },
        );
        #[cfg(test)]
        inject_creation_failure(CreationStage::AfterClaim)?;
        #[cfg(test)]
        inject_creation_failure(CreationStage::AfterBind)?;
        let tree = &*candidate.value.0;
        let node = trusted_proxy_node(tree, proxy_id).ok_or(Error::NativeFailure)?;
        let proxy = unsafe { &*tree.proxies.add(proxy_id as usize) };
        if proxy.categoryBits != category_bits
            || proxy.userData != user_data
            || Aabb::from_raw(node.aabb) != aabb
        {
            return Err(Error::NativeFailure);
        }
        #[cfg(test)]
        inject_creation_failure(CreationStage::AfterPostflight)?;
        #[cfg(test)]
        inject_creation_failure(CreationStage::BeforePublish)?;
        candidate.commit(|_| {
            let resource = entry.resource;
            proxies.insert(proxy_id, entry);
            DynamicTreeProxyId::new(proxy_id, *owner, resource)
        })
    }

    /// Removes a proxy from the tree.
    pub fn destroy_proxy(&mut self, proxy_id: DynamicTreeProxyId) -> Result<()> {
        callback_state::check_not_in_callback()?;
        self.check_owner_healthy()?;
        let proxy_index = self.proxy_index(proxy_id)?;
        let _call = self.enter_call()?;
        let inner = self.inner_mut();
        unsafe { ffi::b3DynamicTree_DestroyProxy(&mut inner.raw, proxy_index) };
        inner.proxies.remove(&proxy_index);

        Ok(())
    }

    /// Moves an existing proxy to a new AABB.
    pub fn move_proxy(&mut self, proxy_id: DynamicTreeProxyId, aabb: Aabb) -> Result<()> {
        callback_state::check_not_in_callback()?;
        self.check_owner_healthy()?;
        let proxy_index = self.proxy_index(proxy_id)?;
        let aabb = aabb.validate_proxy()?;
        let _call = self.enter_call()?;
        let inner = self.inner_mut();
        prepare_tree_edit(&mut inner.raw)?;
        unsafe { ffi::b3DynamicTree_MoveProxy(&mut inner.raw, proxy_index, aabb.into_raw()) };
        inner
            .proxies
            .get_mut(&proxy_index)
            .expect("proxy index validated")
            .proxy
            .aabb = aabb;
        Ok(())
    }

    /// Enlarges an existing proxy AABB without rebuilding the tree.
    ///
    /// The new AABB must strictly contain the current one.
    pub fn enlarge_proxy(&mut self, proxy_id: DynamicTreeProxyId, aabb: Aabb) -> Result<()> {
        callback_state::check_not_in_callback()?;
        self.check_owner_healthy()?;
        let proxy_index = self.proxy_index(proxy_id)?;
        let aabb = aabb.validate_proxy()?;
        let current = self
            .inner()
            .proxies
            .get(&proxy_index)
            .expect("proxy index validated")
            .proxy
            .aabb;
        if !aabb_contains(aabb, current) || aabb_contains(current, aabb) {
            return Err(validation::invalid(
                "dynamic_tree.enlarge_proxy.aabb",
                InvalidValueReason::InvalidCombination,
            ));
        }
        let _call = self.enter_call()?;
        let inner = self.inner_mut();
        unsafe { ffi::b3DynamicTree_EnlargeProxy(&mut inner.raw, proxy_index, aabb.into_raw()) };
        inner
            .proxies
            .get_mut(&proxy_index)
            .expect("proxy index validated")
            .proxy
            .aabb = aabb;
        Ok(())
    }

    /// Replaces the category bits for a proxy.
    pub fn set_category_bits(
        &mut self,
        proxy_id: DynamicTreeProxyId,
        category_bits: u64,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        self.check_owner_healthy()?;
        let proxy_index = self.proxy_index(proxy_id)?;
        let _call = self.enter_call()?;
        let inner = self.inner_mut();
        unsafe { ffi::b3DynamicTree_SetCategoryBits(&mut inner.raw, proxy_index, category_bits) };
        inner
            .proxies
            .get_mut(&proxy_index)
            .expect("proxy index validated")
            .proxy
            .category_bits = category_bits;
        Ok(())
    }

    /// Returns the category bits currently stored by Box3D for a proxy.
    pub fn category_bits(&mut self, proxy_id: DynamicTreeProxyId) -> Result<u64> {
        callback_state::check_not_in_callback()?;
        self.check_owner_healthy()?;
        let proxy_index = self.proxy_index(proxy_id)?;
        let _call = self.enter_call()?;
        Ok(unsafe { ffi::b3DynamicTree_GetCategoryBits(&mut self.inner_mut().raw, proxy_index) })
    }

    /// Returns the Rust-side snapshot for a live proxy.
    pub fn proxy(&self, proxy_id: DynamicTreeProxyId) -> Result<DynamicTreeProxy> {
        callback_state::check_not_in_callback()?;
        self.check_owner_healthy()?;
        Ok(self.proxy_entry(proxy_id)?.proxy)
    }

    /// Returns true when `proxy_id` still refers to a live proxy in this tree.
    ///
    /// Stale and foreign IDs return `Ok(false)`. Callback reentry and terminal
    /// owner poison remain visible as errors.
    pub fn contains_proxy(&self, proxy_id: DynamicTreeProxyId) -> Result<bool> {
        callback_state::check_not_in_callback()?;
        self.check_owner_healthy()?;
        match self.proxy_entry(proxy_id) {
            Ok(_) => Ok(true),
            Err(Error::ForeignHandle { .. } | Error::StaleHandle { .. }) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Returns the number of live proxies stored in the native tree.
    pub fn proxy_count(&self) -> Result<usize> {
        callback_state::check_not_in_callback()?;
        self.check_owner_healthy()?;
        let _call = self.enter_call()?;
        let count = unsafe { ffi::b3DynamicTree_GetProxyCount(&self.inner().raw) };
        usize::try_from(count).map_err(|_| Error::NativeFailure)
    }

    /// Returns the native heap memory currently owned by the tree, in bytes.
    pub fn byte_count(&self) -> Result<usize> {
        callback_state::check_not_in_callback()?;
        self.check_owner_healthy()?;
        let _call = self.enter_call()?;
        let count = unsafe { ffi::b3DynamicTree_GetByteCount(&self.inner().raw) };
        usize::try_from(count).map_err(|_| Error::NativeFailure)
    }

    /// Returns the current height of the native AABB tree.
    pub fn height(&self) -> Result<i32> {
        callback_state::check_not_in_callback()?;
        self.check_owner_healthy()?;
        let _call = self.enter_call()?;
        Ok(unsafe { ffi::b3DynamicTree_GetHeight(&self.inner().raw) })
    }

    /// Returns the tree area ratio reported by Box3D.
    pub fn area_ratio(&self) -> Result<f32> {
        callback_state::check_not_in_callback()?;
        self.check_owner_healthy()?;
        let _call = self.enter_call()?;
        let ratio = unsafe { ffi::b3DynamicTree_GetAreaRatio(&self.inner().raw) };
        if ratio.is_finite() && ratio >= 0.0 {
            Ok(ratio)
        } else {
            Err(Error::NativeFailure)
        }
    }

    /// Returns the root AABB, or `None` when the tree has no proxies.
    pub fn root_bounds(&self) -> Result<Option<Aabb>> {
        callback_state::check_not_in_callback()?;
        self.check_owner_healthy()?;
        if self.inner().proxies.is_empty() {
            return Ok(None);
        }
        let _call = self.enter_call()?;
        let aabb = Aabb::from_raw(unsafe { ffi::b3DynamicTree_GetRootBounds(&self.inner().raw) });
        Ok(Some(aabb.validate().map_err(|_| Error::NativeFailure)?))
    }

    /// Rebuilds the native tree and returns the number of boxes sorted by Box3D.
    pub fn rebuild(&mut self, full_build: bool) -> Result<usize> {
        callback_state::check_not_in_callback()?;
        self.check_owner_healthy()?;
        let _call = self.enter_call()?;
        let inner = self.inner_mut();
        check_traversal(&inner.raw)?;
        let count = unsafe { ffi::b3DynamicTree_Rebuild(&mut inner.raw, full_build) };
        usize::try_from(count).map_err(|_| Error::NativeFailure)
    }

    /// Runs Box3D's internal dynamic-tree validation checks.
    pub fn validate(&self) -> Result<()> {
        callback_state::check_not_in_callback()?;
        self.check_owner_healthy()?;
        let _call = self.enter_call()?;
        unsafe { ffi::b3DynamicTree_Validate(&self.inner().raw) };
        Ok(())
    }

    fn proxy_index(&self, proxy_id: DynamicTreeProxyId) -> Result<i32> {
        let index = proxy_id.into_raw();
        self.proxy_entry(proxy_id)?;
        Ok(index)
    }

    fn check_owner_healthy(&self) -> Result<()> {
        self.inner()
            ._foundation_lease
            .foundation()
            .ensure_healthy()?;
        if self.inner().poisoned.get() {
            Err(Error::OwnerPoisoned)
        } else {
            Ok(())
        }
    }

    fn enter_call(&self) -> Result<callback_state::OwnerCallFrame> {
        self.inner()._foundation_lease.enter_call()
    }

    fn inner(&self) -> &DynamicTreeInner {
        self.inner
            .as_ref()
            .expect("dynamic tree inner is present outside drop")
    }

    fn inner_mut(&mut self) -> &mut DynamicTreeInner {
        self.inner
            .as_mut()
            .expect("dynamic tree inner is present outside drop")
    }

    fn proxy_entry(&self, proxy_id: DynamicTreeProxyId) -> Result<&ProxyEntry> {
        let inner = self.inner();
        if inner.poisoned.get() {
            return Err(Error::OwnerPoisoned);
        }
        if proxy_id.owner != inner.owner {
            return Err(Error::ForeignHandle {
                kind: HandleKind::DynamicTreeProxy,
            });
        }
        let index = proxy_id.into_raw();
        let Some(entry) = inner.proxies.get(&index) else {
            return Err(Error::StaleHandle {
                kind: HandleKind::DynamicTreeProxy,
            });
        };
        if proxy_id.resource == entry.resource {
            Ok(entry)
        } else {
            Err(Error::StaleHandle {
                kind: HandleKind::DynamicTreeProxy,
            })
        }
    }
}

fn proxy_compensation_is_verified(
    tree: &ffi::b3DynamicTree,
    proxy_id: i32,
    baseline_proxy_count: i32,
) -> bool {
    (unsafe { ffi::b3DynamicTree_GetProxyCount(tree) }) == baseline_proxy_count
        && trusted_proxy_node(tree, proxy_id).is_none()
}

fn proxy_identity_is_compensable(tree: &ffi::b3DynamicTree, proxy_id: i32) -> bool {
    trusted_proxy_node(tree, proxy_id).is_some()
}

fn trusted_proxy_node(tree: &ffi::b3DynamicTree, proxy_id: i32) -> Option<&ffi::b3TreeNode> {
    if proxy_id < 0
        || proxy_id >= tree.proxyCapacity
        || tree.proxies.is_null()
        || tree.nodes.is_null()
    {
        return None;
    }
    let index = unsafe { (*tree.proxies.add(proxy_id as usize)).node };
    if index < 0 || index >= tree.nodeEnd || index >= tree.nodeCapacity {
        return None;
    }
    let node = unsafe { &*tree.nodes.add(index as usize) };
    (node.flagIndex & (1 << 31) != 0 && node.flagIndex & 0x3fff_ffff == proxy_id as u32)
        .then_some(node)
}

impl DynamicTreeInner {
    fn destroy(self) {
        let mut owner = callback_state::RetainOnUnwind::new(self);
        if !owner.raw.nodes.is_null() {
            unsafe { ffi::b3DynamicTree_Destroy(&mut owner.raw) };
        }
        owner.finish();
    }
}

impl Drop for DynamicTree {
    fn drop(&mut self) {
        let Some(inner) = self.inner.take() else {
            return;
        };

        if callback_state::in_callback() {
            callback_state::defer_local_cleanup_or_retain(move || inner.destroy());
        } else {
            inner.destroy();
        }
    }
}

fn aabb_contains(outer: Aabb, inner: Aabb) -> bool {
    outer.lower_bound.x <= inner.lower_bound.x
        && outer.lower_bound.y <= inner.lower_bound.y
        && outer.lower_bound.z <= inner.lower_bound.z
        && inner.upper_bound.x <= outer.upper_bound.x
        && inner.upper_bound.y <= outer.upper_bound.y
        && inner.upper_bound.z <= outer.upper_bound.z
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::creation_transaction::{
        force_creation_failure, force_next_compensation_mismatch,
    };

    fn aabb(lower: f32, upper: f32) -> Aabb {
        Aabb {
            lower_bound: Vec3::new(lower, lower, lower),
            upper_bound: Vec3::new(upper, upper, upper),
        }
    }

    #[test]
    fn growth_checks_even_node_pairs_and_recycled_slots_without_allocating() -> Result<()> {
        Foundation::initialize_default()?;
        let tree = DynamicTree::new()?;
        let mut raw = tree.inner().raw;
        let max_nodes = i32::MAX as usize / validation::native_abi().tree_node_size;
        raw.nodeCapacity = (max_nodes & !1) as i32;
        raw.nodeEnd = raw.nodeCapacity;
        assert!(matches!(
            check_insert_capacity(&raw),
            Err(Error::InvalidValue {
                reason: InvalidValueReason::OutOfRange,
                ..
            })
        ));
        raw.pairFreeList = 2;
        check_insert_capacity(&raw)?;
        raw.proxyCapacity = i32::MAX / size_of::<ffi::b3TreeProxy>() as i32;
        raw.proxyFreeList = -1;
        assert!(check_insert_capacity(&raw).is_err());
        Ok(())
    }

    #[test]
    fn recycled_native_proxy_slot_receives_a_new_resource_token() -> Result<()> {
        crate::Foundation::initialize_default()?;
        let mut tree = DynamicTree::new()?;
        let first = tree.create_proxy(aabb(-1.0, 1.0), 1)?;
        tree.destroy_proxy(first)?;

        let replacement = tree.create_proxy(aabb(-1.0, 1.0), 2)?;
        assert_eq!(replacement.index, first.index);
        assert_ne!(replacement.resource, first.resource);
        assert_eq!(
            tree.proxy(first),
            Err(Error::StaleHandle {
                kind: HandleKind::DynamicTreeProxy,
            })
        );
        assert_eq!(tree.proxy(replacement)?.user_data, 2);
        Ok(())
    }

    #[test]
    fn invalid_cast_clip_reports_precise_validation_error() {
        assert_eq!(
            DynamicTreeCastControl::Clip(f32::NAN).into_raw(1.0),
            Err(Error::InvalidValue {
                context: "dynamic_tree.cast.clip_fraction",
                reason: InvalidValueReason::NonFinite,
            })
        );
        assert_eq!(
            DynamicTreeCastControl::Clip(2.0).into_raw(1.0),
            Err(Error::InvalidValue {
                context: "dynamic_tree.cast.clip_fraction",
                reason: InvalidValueReason::OutOfRange,
            })
        );
    }

    #[test]
    fn proxy_mutations_reject_huge_spans_on_each_axis() -> Result<()> {
        Foundation::initialize_default()?;
        let mut tree = DynamicTree::new()?;
        let original = aabb(0.0, 1.0);
        let id = tree.create_proxy(original, 0)?;
        let limit = if cfg!(feature = "double-precision") {
            1.0e9
        } else {
            100_000.0
        };
        for upper in [[limit, 1.0, 1.0], [1.0, limit, 1.0], [1.0, 1.0, limit]] {
            let huge = Aabb {
                upper_bound: upper.into(),
                ..original
            };
            assert!(matches!(
                tree.create_proxy(huge, 1),
                Err(Error::InvalidValue { .. })
            ));
            assert!(matches!(
                tree.move_proxy(id, huge),
                Err(Error::InvalidValue { .. })
            ));
            assert!(matches!(
                tree.enlarge_proxy(id, huge),
                Err(Error::InvalidValue { .. })
            ));
            assert_eq!(tree.proxy(id)?.aabb, original);
            assert_eq!(tree.proxy_count()?, 1);
        }
        Ok(())
    }

    #[test]
    fn excessive_capacity_is_a_caller_input_error() {
        for capacity in [1 << 30, usize::MAX] {
            assert!(matches!(
                DynamicTree::with_capacity(capacity),
                Err(Error::InvalidValue {
                    context: "dynamic_tree.proxy_capacity",
                    reason: InvalidValueReason::OutOfRange,
                })
            ));
        }
    }

    #[test]
    fn creation_transaction_proxy_compensates_every_fallible_stage() -> Result<()> {
        crate::Foundation::initialize_default()?;
        let stages = [
            CreationStage::AfterClaim,
            CreationStage::AfterBind,
            CreationStage::AfterPostflight,
            CreationStage::BeforePublish,
        ];

        for (index, stage) in stages.into_iter().enumerate() {
            let mut tree = DynamicTree::new()?;
            let retained = tree.create_proxy(aabb(-1.0, 1.0), index as u64)?;
            force_creation_failure(stage);

            assert_eq!(
                tree.create_proxy_with_category_bits(
                    aabb(2.0, 3.0),
                    1_u64 << index,
                    100 + index as u64,
                ),
                Err(Error::NativeFailure)
            );
            assert_eq!(tree.proxy_count()?, 1);
            assert_eq!(tree.inner().proxies.len(), 1);
            assert_eq!(tree.contains_proxy(retained), Ok(true));

            let replacement = tree.create_proxy(aabb(2.0, 3.0), 200 + index as u64)?;
            assert_eq!(tree.proxy_count()?, 2);
            assert_eq!(tree.contains_proxy(replacement), Ok(true));
        }
        Ok(())
    }

    #[test]
    fn creation_transaction_commit_disarm_fault_poisons_published_tree() -> Result<()> {
        crate::Foundation::initialize_default()?;
        let mut tree = DynamicTree::new()?;
        force_creation_failure(CreationStage::BeforeCommitDisarm);
        assert_eq!(
            tree.create_proxy(aabb(-1.0, 1.0), 1),
            Err(Error::NativeFailure)
        );
        assert!(tree.inner().poisoned.get());
        assert_eq!(tree.inner().proxies.len(), 1);
        assert_eq!(
            unsafe { ffi::b3DynamicTree_GetProxyCount(&tree.inner().raw) },
            0
        );
        assert_eq!(tree.proxy_count(), Err(Error::OwnerPoisoned));
        drop(tree);
        Ok(())
    }

    #[test]
    fn creation_transaction_mismatch_poisons_tree_but_drop_remains_finite() -> Result<()> {
        crate::Foundation::initialize_default()?;
        let mut tree = DynamicTree::new()?;
        let retained = tree.create_proxy(aabb(-1.0, 1.0), 1)?;
        force_creation_failure(CreationStage::AfterClaim);
        force_next_compensation_mismatch();

        assert_eq!(
            tree.create_proxy(aabb(2.0, 3.0), 2),
            Err(Error::NativeFailure)
        );
        assert!(tree.inner().poisoned.get());
        assert_eq!(tree.proxy_count(), Err(Error::OwnerPoisoned));
        assert_eq!(tree.proxy(retained), Err(Error::OwnerPoisoned));
        assert_eq!(tree.contains_proxy(retained), Err(Error::OwnerPoisoned));
        assert_eq!(tree.inner().proxies.len(), 1);

        drop(tree);
        Ok(())
    }

    #[test]
    fn creation_transaction_rejects_count_only_compensation_proof() -> Result<()> {
        crate::Foundation::initialize_default()?;
        let mut tree = DynamicTree::new()?;
        let candidate = tree.create_proxy(aabb(-1.0, 1.0), 1)?;
        let baseline = unsafe { ffi::b3DynamicTree_GetProxyCount(&tree.inner().raw) };

        assert_eq!(baseline, 1);
        assert!(trusted_proxy_node(&tree.inner().raw, candidate.into_raw()).is_some());
        assert!(!proxy_compensation_is_verified(
            &tree.inner().raw,
            candidate.into_raw(),
            baseline,
        ));
        Ok(())
    }
}
