use crate::error::{Error, InvalidValueReason, Result};
use crate::types::{Matrix3, Pos, Quat, Transform, Vec3};
pub(crate) use boxddd_sys::native_abi;
use std::ffi::CString;

#[inline]
pub(crate) const fn invalid(context: &'static str, reason: InvalidValueReason) -> Error {
    Error::InvalidValue { context, reason }
}

#[inline]
pub(crate) fn finite(context: &'static str, value: f32) -> Result<()> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(invalid(context, InvalidValueReason::NonFinite))
    }
}

#[inline]
pub(crate) fn nonnegative(context: &'static str, value: f32) -> Result<()> {
    finite(context, value)?;
    if value >= 0.0 {
        Ok(())
    } else {
        Err(invalid(context, InvalidValueReason::OutOfRange))
    }
}

#[inline]
pub(crate) fn positive(context: &'static str, value: f32) -> Result<()> {
    finite(context, value)?;
    if value > 0.0 {
        Ok(())
    } else {
        Err(invalid(context, InvalidValueReason::OutOfRange))
    }
}

#[inline]
pub(crate) fn ordered(context: &'static str, lower: f32, upper: f32) -> Result<()> {
    finite(context, lower)?;
    finite(context, upper)?;
    if lower <= upper {
        Ok(())
    } else {
        Err(invalid(context, InvalidValueReason::InvalidCombination))
    }
}

#[inline]
pub(crate) fn vec3(context: &'static str, value: Vec3) -> Result<()> {
    if value.x.is_finite() && value.y.is_finite() && value.z.is_finite() {
        Ok(())
    } else {
        Err(invalid(context, InvalidValueReason::NonFinite))
    }
}

#[inline]
pub(crate) fn matrix3(context: &'static str, value: Matrix3) -> Result<()> {
    vec3(context, value.cx)?;
    vec3(context, value.cy)?;
    vec3(context, value.cz)
}

#[inline]
pub(crate) fn rotatable_vec3(context: &'static str, value: Vec3) -> Result<Vec3> {
    vec3(context, value)?;
    if value.x.abs().max(value.y.abs()).max(value.z.abs()) > f32::MAX / 16.0 {
        return Err(invalid(context, InvalidValueReason::OutOfRange));
    }
    Ok(value)
}

#[inline]
pub(crate) fn relative_position(context: &'static str, point: Pos, origin: Pos) -> Result<Vec3> {
    #[cfg(feature = "double-precision")]
    let delta = Vec3::new(
        (point.x - origin.x) as f32,
        (point.y - origin.y) as f32,
        (point.z - origin.z) as f32,
    );
    #[cfg(not(feature = "double-precision"))]
    let delta = Vec3::new(point.x - origin.x, point.y - origin.y, point.z - origin.z);
    vec3(context, delta)?;
    Ok(delta)
}

#[inline]
pub(crate) fn position(context: &'static str, value: Pos) -> Result<()> {
    if value.x.is_finite() && value.y.is_finite() && value.z.is_finite() {
        Ok(())
    } else {
        Err(invalid(context, InvalidValueReason::NonFinite))
    }
}

#[inline]
pub(crate) fn quaternion(context: &'static str, value: Quat) -> Result<()> {
    vec3(context, value.v)?;
    finite(context, value.s)?;
    let magnitude_squared =
        value.v.x * value.v.x + value.v.y * value.v.y + value.v.z * value.v.z + value.s * value.s;
    let tolerance = 20.0 * f32::EPSILON;
    if 1.0 - tolerance < magnitude_squared && magnitude_squared < 1.0 + tolerance {
        Ok(())
    } else {
        Err(invalid(context, InvalidValueReason::Malformed))
    }
}

#[inline]
pub(crate) fn transform(context: &'static str, value: Transform) -> Result<()> {
    vec3(context, value.p)?;
    quaternion(context, value.q)
}

pub(crate) fn c_string_value(context: &'static str, value: &str) -> Result<()> {
    count_i32(context, value.len())?;
    if value.as_bytes().contains(&0) {
        Err(invalid(context, InvalidValueReason::InteriorNul))
    } else {
        Ok(())
    }
}

pub(crate) fn c_string(context: &'static str, value: &str) -> Result<CString> {
    count_i32(context, value.len())?;
    CString::new(value).map_err(|_| invalid(context, InvalidValueReason::InteriorNul))
}

pub(crate) fn optional_c_string(
    context: &'static str,
    value: Option<&str>,
) -> Result<Option<CString>> {
    value.map(|value| c_string(context, value)).transpose()
}

pub(crate) fn length_units_per_meter() -> Result<f32> {
    Ok(super::foundation::Foundation::get()?
        .config()
        .length_units_per_meter)
}

/// Matches b3IsValidRay, including its strict upper bound at the active scale.
pub(crate) fn ray_max_fraction(context: &'static str, fraction: f32) -> Result<()> {
    nonnegative(context, fraction)?;
    if fraction >= native_abi().huge(length_units_per_meter()?) {
        return Err(invalid(context, InvalidValueReason::OutOfRange));
    }
    Ok(())
}

pub(crate) fn name_length(context: &'static str, len: usize) -> Result<()> {
    if len > 64 * 1024 {
        return Err(invalid(context, InvalidValueReason::OutOfRange));
    }
    Ok(())
}

pub(crate) fn count_i32(context: &'static str, value: usize) -> Result<i32> {
    i32::try_from(value).map_err(|_| invalid(context, InvalidValueReason::OutOfRange))
}

pub(crate) fn unit_vector(context: &'static str, value: Vec3) -> Result<()> {
    vec3(context, value)?;
    if (value.x * value.x + value.y * value.y + value.z * value.z - 1.0).abs()
        < 100.0 * f32::EPSILON
    {
        Ok(())
    } else {
        Err(invalid(context, InvalidValueReason::Malformed))
    }
}

/// Mirrors b3DynamicTree_Create, including its minimum capacity and signed
/// node count. Each native array must fit in a single addressable allocation.
pub(crate) fn tree_capacity(context: &'static str, capacity: i32) -> Result<()> {
    check_tree_allocations(
        context,
        capacity,
        (i32::MAX as usize).min(isize::MAX as usize),
    )
}

fn check_tree_allocations(context: &'static str, capacity: i32, max_bytes: usize) -> Result<()> {
    use boxddd_sys::ffi;
    let overflow = || invalid(context, InvalidValueReason::OutOfRange);
    if capacity < 0 {
        return Err(overflow());
    }
    let proxies = capacity.max(16);
    let nodes = proxies.checked_mul(2).ok_or_else(overflow)? as usize;
    for (count, stride) in [
        (nodes, size_of::<ffi::b3TreeNode>()),
        (nodes, size_of::<i32>()),
        (proxies as usize, size_of::<ffi::b3TreeProxy>()),
    ] {
        count
            .checked_mul(stride)
            .filter(|&bytes| bytes <= max_bytes)
            .ok_or_else(overflow)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_capacity_obeys_32_bit_allocation_limits_on_any_host() {
        let limit = i32::MAX as usize;
        assert_eq!(check_tree_allocations("tree", (1 << 25) - 1, limit), Ok(()));
        for capacity in [1 << 25, 1 << 26, 1 << 30] {
            assert_eq!(
                check_tree_allocations("tree", capacity, limit),
                Err(invalid("tree", InvalidValueReason::OutOfRange))
            );
        }
    }
}
