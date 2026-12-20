use crate::core::{callback_state, debug_checks, validation};
use crate::error::{Error, InvalidValueReason, Result};
use crate::types::{BodyId, JointId, Quat, Transform, Vec3};
use crate::world::World;
use boxddd_sys::ffi;

mod defs;
pub use defs::*;

macro_rules! family_method {
    ($world:expr, $joint:expr, $ty:expr, $body:block) => {{
        let _call = enter_typed_joint_call($world, $joint, $ty)?;
        let result = $body;
        Ok(result)
    }};
}

mod distance;
mod motor;
mod parallel;
mod prismatic;
mod revolute;
mod spherical;
mod wheel;
mod world_api;

#[inline]
fn validate_length_range(context: &'static str, lower: f32, upper: f32) -> Result<()> {
    validation::nonnegative(context, lower)?;
    validation::nonnegative(context, upper)?;
    validation::ordered(context, lower, upper)
}

mod extra;
pub use extra::Axis;
#[inline]
fn enter_typed_joint_call(
    world: &World,
    joint_id: JointId,
    expected: JointType,
) -> Result<callback_state::OwnerCallFrame> {
    let call = world.enter_joint_call(joint_id)?;
    let actual = JointType::from_raw(unsafe { ffi::b3Joint_GetType(joint_id.into_raw()) })
        .ok_or(Error::NativeFailure)?;
    if actual == expected {
        Ok(call)
    } else {
        Err(validation::invalid(
            "joint.type",
            InvalidValueReason::InvalidCombination,
        ))
    }
}
