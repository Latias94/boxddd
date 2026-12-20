mod compound;
mod geometry;
mod height_field;
mod hull;
mod layout;
mod material;
mod mesh;

pub use compound::*;
pub use geometry::*;
pub use height_field::*;
pub(crate) use hull::validate_transformed_hull;
pub use hull::{Hull, ShapeHull};
pub(crate) use layout::allocation;
pub use layout::{
    validate_compound_layout, validate_grid_mesh_layout, validate_grid_mesh_layout_with_options,
    validate_height_field_layout, validate_mesh_scale,
};
pub use material::*;
pub use mesh::*;

use crate::core::callback_state;
use crate::core::foundation::{Foundation, OrdinaryLease};
use crate::core::validation;
use crate::error::{Error, InvalidValueReason, Result};
use crate::types::Vec3;
#[cfg(test)]
use std::cell::RefCell;
use std::ptr::NonNull;

#[cfg(test)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ShapeDropEvent {
    NativeShape,
    MeshBacking,
    HeightFieldBacking,
    CompoundBacking,
}

#[cfg(test)]
thread_local! {
    static SHAPE_DROP_TRACE: RefCell<Option<Vec<ShapeDropEvent>>> = const { RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn begin_shape_drop_trace() {
    SHAPE_DROP_TRACE.with(|trace| *trace.borrow_mut() = Some(Vec::new()));
}

#[cfg(test)]
pub(crate) fn record_shape_drop(event: ShapeDropEvent) {
    SHAPE_DROP_TRACE.with(|trace| {
        if let Some(events) = trace.borrow_mut().as_mut() {
            events.push(event);
        }
    });
}

#[cfg(test)]
pub(crate) fn take_shape_drop_trace() -> Vec<ShapeDropEvent> {
    SHAPE_DROP_TRACE.with(|trace| trace.borrow_mut().take().unwrap_or_default())
}

fn cleanup_local_owner<T: 'static>(inner: T, destroy: fn(T)) {
    if callback_state::in_callback() {
        callback_state::defer_local_cleanup_or_retain(move || destroy(inner));
    } else {
        destroy(inner);
    }
}

fn create_native_owner<T>(create: impl FnOnce() -> *mut T) -> Result<(NonNull<T>, OrdinaryLease)> {
    let foundation_lease = Foundation::get()?.acquire_ordinary()?;
    let raw = NonNull::new(create()).ok_or(Error::NativeFailure)?;
    Ok((raw, foundation_lease))
}

fn validate_positive_vec3(context: &'static str, value: Vec3) -> Result<Vec3> {
    validation::vec3(context, value)?;
    if value.x <= 0.0 || value.y <= 0.0 || value.z <= 0.0 {
        Err(validation::invalid(context, InvalidValueReason::OutOfRange))
    } else {
        Ok(value)
    }
}
