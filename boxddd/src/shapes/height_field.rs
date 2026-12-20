use super::{MeshTriangleHit, layout, validate_positive_vec3};
#[cfg(test)]
use super::{ShapeDropEvent, record_shape_drop};
use super::{cleanup_local_owner, create_native_owner};
use crate::core::callback_state::LocalCallbackState;
use crate::core::foundation::OrdinaryLease;
use crate::core::{callback_state, validation};
use crate::error::{InvalidValueReason, Result};
use crate::types::{Aabb, Vec3};
use boxddd_sys::ffi;
use std::ffi::c_void;
use std::marker::PhantomData;
use std::ptr::NonNull;
use std::rc::Rc;

/// Height-field material marker that makes a cell behave as a hole.
pub const HEIGHT_FIELD_HOLE: u8 = ffi::B3_HEIGHT_FIELD_HOLE as u8;

fn invalid_scale() -> crate::error::Error {
    validation::invalid("height_field.scale", InvalidValueReason::OutOfRange)
}

fn validate_scale(rows: i32, cols: i32, scale: Vec3) -> Result<(f32, f32)> {
    validate_positive_vec3("height_field.scale", scale)?;
    let limit = validation::native_abi().huge(validation::length_units_per_meter()?);
    let steps = |count: i32, spacing: f32| {
        let extent = (count - 1) as f32 * spacing;
        if !extent.is_finite() || extent > limit || count - 1 > 1 << 24 {
            return Err(invalid_scale());
        }
        let (mut min, mut max) = (spacing, spacing);
        let mut previous = spacing;
        for index in 2..count {
            let next = index as f32 * spacing;
            let step = next - previous;
            min = min.min(step);
            max = max.max(step);
            previous = next;
        }
        Ok((min, max))
    };
    let (min_x, sx) = steps(cols, scale.x)?;
    let (min_z, sz) = steps(rows, scale.z)?;
    let min_area = min_x * min_z;
    let max_area = sx * sz;
    if min_area * min_area <= 0.0 || !(max_area * max_area).is_finite() {
        return Err(invalid_scale());
    }
    Ok((sx, sz))
}

fn validate_sloped_normals((sx, sz): (f32, f32), max_dh: f32) -> Result<()> {
    let (nx, ny, nz) = (max_dh * sz, sx * sz, sx * max_dh);
    let edge_squared = sx * sx + max_dh * max_dh + sz * sz;
    let normal_squared = nx * nx + ny * ny + nz * nz;
    if !edge_squared.is_finite()
        || !normal_squared.is_finite()
        || (max_dh > 0.0 && (nx == 0.0 || nz == 0.0))
    {
        return Err(invalid_scale());
    }
    Ok(())
}

fn max_cell_delta(heights: &[f32], cols: usize, min: f32, max: f32, sy: f32) -> Result<f32> {
    if min == max {
        return Ok(0.0);
    }
    let slop = validation::native_abi().linear_slop(validation::length_units_per_meter()?);
    let step = (max - min).max(slop) / f32::from(u16::MAX);
    let inverse = step.recip();
    if !inverse.is_finite() {
        return Err(invalid_scale());
    }
    let decode = |height: f32| {
        let quantized = ((height - min) * inverse) as u16;
        (min + step * f32::from(quantized)) * sy
    };
    let mut largest = 0.0_f32;
    for (index, &height) in heights.iter().enumerate() {
        let scaled = decode(height);
        if !scaled.is_finite() {
            return Err(invalid_scale());
        }
        let delta =
            |neighbor: f32| ((height - neighbor).abs() * sy).max((scaled - decode(neighbor)).abs());
        if index % cols != 0 {
            largest = largest.max(delta(heights[index - 1]));
        }
        if index >= cols {
            largest = largest.max(delta(heights[index - cols]));
            if index % cols != cols - 1 {
                largest = largest.max(delta(heights[index - cols + 1]));
            }
        }
    }
    Ok(largest)
}

fn clamp_height_field_query_bounds(
    a: Aabb,
    field: &ffi::b3HeightFieldData,
) -> Result<Option<Aabb>> {
    let b = Aabb::from_raw(field.aabb).validate()?;
    // Native bounds use the input samples, but b3QueryHeightField tests
    // decompressed triangles. Leave room for truncation and f32 rounding.
    let margin = field.scale.y
        * (field.heightScale
            + 4.0 * f32::EPSILON * field.minHeight.abs().max(field.maxHeight.abs()));
    if a.upper_bound.x < b.lower_bound.x
        || a.lower_bound.x > b.upper_bound.x
        || a.upper_bound.y < b.lower_bound.y - margin
        || a.lower_bound.y > b.upper_bound.y + margin
        || a.upper_bound.z < b.lower_bound.z
        || a.lower_bound.z > b.upper_bound.z
    {
        Ok(None)
    } else {
        Aabb {
            lower_bound: Vec3::new(
                a.lower_bound.x.max(b.lower_bound.x),
                a.lower_bound.y,
                a.lower_bound.z.max(b.lower_bound.z),
            ),
            upper_bound: Vec3::new(
                a.upper_bound.x.min(b.upper_bound.x),
                a.upper_bound.y,
                a.upper_bound.z.min(b.upper_bound.z),
            ),
        }
        .validate()
        .map(Some)
    }
}

fn min_max_finite(values: &[f32]) -> Option<(f32, f32)> {
    let mut iter = values.iter().copied();
    let first = iter.next()?;
    if !first.is_finite() {
        return None;
    }
    let mut min = first;
    let mut max = first;
    for value in iter {
        if !value.is_finite() {
            return None;
        }
        min = min.min(value);
        max = max.max(value);
    }
    Some((min, max))
}

#[derive(Clone, Debug)]
/// Builder for `HeightField`.
pub struct HeightFieldBuilder {
    row_count: i32,
    column_count: i32,
    heights: Vec<f32>,
    material_indices: Option<Vec<u8>>,
    clockwise_winding: bool,
}

impl HeightFieldBuilder {
    #[inline]
    /// Starts a height-field builder from row count, column count, and samples.
    pub fn new(row_count: i32, column_count: i32, heights: impl Into<Vec<f32>>) -> Self {
        Self {
            row_count,
            column_count,
            heights: heights.into(),
            material_indices: None,
            clockwise_winding: false,
        }
    }

    #[inline]
    /// Sets one material index per height-field cell.
    pub fn material_indices(mut self, material_indices: impl Into<Vec<u8>>) -> Self {
        self.material_indices = Some(material_indices.into());
        self
    }

    #[inline]
    /// Sets whether cells use clockwise triangle winding.
    pub fn clockwise_winding(mut self, clockwise_winding: bool) -> Self {
        self.clockwise_winding = clockwise_winding;
        self
    }

    #[inline]
    /// Builds owned height-field data using the supplied sample scale.
    pub fn build(self, scale: impl Into<Vec3>) -> Result<HeightField> {
        HeightField::from_samples(
            self.row_count,
            self.column_count,
            &self.heights,
            scale,
            self.material_indices.as_deref(),
            self.clockwise_winding,
        )
    }
}

#[derive(Debug)]
/// Owned height-field data allocated by Box3D.
///
/// Height fields own native memory and are intentionally not `Send` or `Sync`.
pub struct HeightField {
    inner: Option<HeightFieldInner>,
}

#[derive(Debug)]
struct HeightFieldInner {
    raw: NonNull<ffi::b3HeightFieldData>,
    _foundation_lease: OrdinaryLease,
    _not_send_sync: PhantomData<Rc<()>>,
}

impl HeightFieldInner {
    fn destroy(self) {
        let owner = callback_state::RetainOnUnwind::new(self);
        unsafe { ffi::b3DestroyHeightField(owner.raw.as_ptr()) };
        #[cfg(test)]
        record_shape_drop(ShapeDropEvent::HeightFieldBacking);
        owner.finish();
    }
}

impl HeightField {
    #[inline]
    /// Starts a height-field builder from row count, column count, and samples.
    pub fn builder(
        row_count: i32,
        column_count: i32,
        heights: impl Into<Vec<f32>>,
    ) -> HeightFieldBuilder {
        HeightFieldBuilder::new(row_count, column_count, heights)
    }

    /// Creates a height field from explicit samples.
    pub fn from_samples(
        row_count: i32,
        column_count: i32,
        heights: impl AsRef<[f32]>,
        scale: impl Into<Vec3>,
        material_indices: Option<&[u8]>,
        clockwise_winding: bool,
    ) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        let scale = scale.into();
        let heights = heights.as_ref();
        let sample_count = layout::height_count(row_count, column_count)?;
        if heights.len() != sample_count {
            return Err(validation::invalid(
                "height_field.heights",
                InvalidValueReason::InvalidCombination,
            ));
        }
        let spacing = validate_scale(row_count, column_count, scale)?;

        let cell_count = (row_count as usize - 1) * (column_count as usize - 1);
        if let Some(material_indices) = material_indices
            && material_indices.len() != cell_count
        {
            return Err(validation::invalid(
                "height_field.material_indices",
                InvalidValueReason::InvalidCombination,
            ));
        }

        let (global_minimum_height, global_maximum_height) =
            min_max_finite(heights).ok_or_else(|| {
                validation::invalid("height_field.heights", InvalidValueReason::NonFinite)
            })?;
        if !(global_maximum_height - global_minimum_height).is_finite()
            || !(global_minimum_height * scale.y).is_finite()
            || !(global_maximum_height * scale.y).is_finite()
        {
            return Err(validation::invalid(
                "height_field.heights",
                InvalidValueReason::OutOfRange,
            ));
        }
        let max_dh = max_cell_delta(
            heights,
            column_count as usize,
            global_minimum_height,
            global_maximum_height,
            scale.y,
        )?;
        validate_sloped_normals(spacing, max_dh)?;
        let mut heights = heights.to_vec();
        let mut materials = material_indices.map(<[u8]>::to_vec);
        let def = ffi::b3HeightFieldDef {
            heights: heights.as_mut_ptr(),
            materialIndices: materials
                .as_mut()
                .map_or(std::ptr::null_mut(), |materials| materials.as_mut_ptr()),
            scale: scale.into_raw(),
            countX: column_count,
            countZ: row_count,
            globalMinimumHeight: global_minimum_height,
            globalMaximumHeight: global_maximum_height,
            clockwiseWinding: clockwise_winding,
        };

        Self::from_native(|| unsafe { ffi::b3CreateHeightField(&def) })
    }

    /// Creates a generated grid height field.
    pub fn grid(
        row_count: i32,
        column_count: i32,
        scale: impl Into<Vec3>,
        make_holes: bool,
    ) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        let scale = scale.into();
        layout::height_count(row_count, column_count)?;
        let spacing = validate_scale(row_count, column_count, scale)?;
        validate_sloped_normals(spacing, 0.0)?;
        Self::from_native(|| unsafe {
            ffi::b3CreateGrid(row_count, column_count, scale.into_raw(), make_holes)
        })
    }

    /// Creates a generated wave height field.
    pub fn wave(
        row_count: i32,
        column_count: i32,
        scale: impl Into<Vec3>,
        row_frequency: f32,
        column_frequency: f32,
        make_holes: bool,
    ) -> Result<Self> {
        callback_state::check_not_in_callback()?;
        let scale = scale.into();
        layout::height_count(row_count, column_count)?;
        let spacing = validate_scale(row_count, column_count, scale)?;
        let max_dh = (2.0 + 512.0 / f32::from(u16::MAX)) * scale.y;
        validate_sloped_normals(spacing, max_dh)?;
        validation::finite("height_field.row_frequency", row_frequency)?;
        validation::finite("height_field.column_frequency", column_frequency)?;
        if !(std::f32::consts::TAU * row_frequency * (row_count - 1) as f32).is_finite()
            || !(std::f32::consts::TAU * column_frequency * (column_count - 1) as f32).is_finite()
        {
            return Err(validation::invalid(
                "height_field.frequency",
                InvalidValueReason::OutOfRange,
            ));
        }
        Self::from_native(|| unsafe {
            ffi::b3CreateWave(
                row_count,
                column_count,
                scale.into_raw(),
                row_frequency,
                column_frequency,
                make_holes,
            )
        })
    }

    #[inline]
    /// Returns the native byte count of the height-field data.
    pub fn byte_count(&self) -> i32 {
        unsafe { self.inner().raw.as_ref().byteCount }
    }

    #[inline]
    /// Returns the number of sample rows.
    pub fn row_count(&self) -> i32 {
        unsafe { self.inner().raw.as_ref().rowCount }
    }

    #[inline]
    /// Returns the number of sample columns.
    pub fn column_count(&self) -> i32 {
        unsafe { self.inner().raw.as_ref().columnCount }
    }

    /// Preflight the full local sweep before Box3D converts either corner
    /// to grid coordinates. A stationary proxy also covers overlap queries.
    pub(crate) fn check_query(
        &self,
        points: &[Vec3],
        radius: f32,
        translation: Vec3,
        fraction: f32,
    ) -> Result<bool> {
        let field = unsafe { self.inner().raw.as_ref() };
        let invalid =
            || validation::invalid("height_field.query_bounds", InvalidValueReason::OutOfRange);
        let mut lo = points[0];
        let mut hi = points[0];
        for &p in points {
            if !p.is_valid() {
                return Err(invalid());
            }
            lo.x = lo.x.min(p.x);
            lo.y = lo.y.min(p.y);
            lo.z = lo.z.min(p.z);
            hi.x = hi.x.max(p.x);
            hi.y = hi.y.max(p.y);
            hi.z = hi.z.max(p.z);
        }
        let sweep = |min: f32, max: f32, velocity: f32| {
            let delta = velocity * fraction;
            (min - radius + delta.min(0.0), max + radius + delta.max(0.0))
        };
        let x = sweep(lo.x, hi.x, translation.x);
        let z = sweep(lo.z, hi.z, translation.z);
        if x.1 < 0.0 || z.1 < 0.0 || x.0 > field.aabb.upperBound.x || z.0 > field.aabb.upperBound.z
        {
            return Ok(false);
        }
        let y = sweep(lo.y, hi.y, translation.y);
        // b3RayCastAABB computes the squared length in f32. An infinite
        // length can yield NaN clip fractions even for a purely vertical ray.
        let dx = fraction * translation.x;
        let dy = fraction * translation.y;
        let dz = fraction * translation.z;
        if !(dx * dx + dy * dy + dz * dz).is_finite()
            || !(y.0 + y.1).is_finite()
            || !(y.1 - y.0).is_finite()
        {
            return Err(invalid());
        }
        let span = |(min, max): (f32, f32), scale: f32, count: i32| -> Result<(f64, f64)> {
            // DDA reconstructs leading and trailing corners using the center,
            // extents and clipped delta. Allow for rounding and integer steps.
            let limit = i32::MAX as f32 * (1.0 - 32.0 * f32::EPSILON);
            let first = (min / scale).floor();
            let last = (max / scale).floor();
            if first <= -limit || last >= limit {
                return Err(invalid());
            }
            let first = f64::from(first);
            let last = f64::from(last);
            let inside = (last.min(f64::from(count - 2)) - first.max(0.0) + 1.0).max(0.0);
            Ok((inside, last - first + 1.0 - inside))
        };
        let (_, outside_columns) = span(x, field.scale.x, field.columnCount)?;
        let (inside_rows, outside_rows) = span(z, field.scale.z, field.rowCount)?;
        // C skips out-of-grid rows but still walks every column of each
        // in-range row. Bound wasted work even for representable indices.
        const MAX_OUTSIDE_STEPS: f64 = (1 << 20) as f64;
        if outside_rows + inside_rows * outside_columns > MAX_OUTSIDE_STEPS {
            return Err(invalid());
        }
        Ok(true)
    }

    fn as_view(&self) -> ShapeHeightField<'_> {
        ShapeHeightField::from_raw(unsafe { self.inner().raw.as_ref() })
    }

    /// Collects height-field triangles whose bounds overlap an AABB.
    pub fn query_triangles(&self, bounds: Aabb) -> Result<Vec<MeshTriangleHit>> {
        self.as_view().query_triangles(bounds)
    }

    /// Writes height-field triangles whose bounds overlap an AABB into `out`.
    pub fn query_triangles_into(&self, bounds: Aabb, out: &mut Vec<MeshTriangleHit>) -> Result<()> {
        self.as_view().query_triangles_into(bounds, out)
    }

    /// Visits height-field triangles whose bounds overlap an AABB.
    pub fn visit_triangles<F>(&self, bounds: Aabb, visitor: F) -> Result<()>
    where
        F: FnMut(MeshTriangleHit),
    {
        self.as_view().visit_triangles(bounds, visitor)
    }

    #[inline]
    pub(crate) fn as_ptr(&self) -> *const ffi::b3HeightFieldData {
        self.inner().raw.as_ptr()
    }

    fn from_native(create: impl FnOnce() -> *mut ffi::b3HeightFieldData) -> Result<Self> {
        create_native_owner(create)
            .map(|(raw, foundation_lease)| HeightFieldInner {
                raw,
                _foundation_lease: foundation_lease,
                _not_send_sync: PhantomData,
            })
            .map(|inner| Self { inner: Some(inner) })
    }

    fn inner(&self) -> &HeightFieldInner {
        self.inner
            .as_ref()
            .expect("live height field always owns its complete inner")
    }
}

impl Drop for HeightField {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.take() {
            cleanup_local_owner(inner, HeightFieldInner::destroy);
        }
    }
}

struct HeightFieldTriangleQueryContext<F> {
    bounds: Aabb,
    visitor: F,
    state: LocalCallbackState,
}

unsafe extern "C" fn height_field_triangle_query_trampoline<F>(
    a: ffi::b3Vec3,
    b: ffi::b3Vec3,
    c: ffi::b3Vec3,
    triangle_index: i32,
    context: *mut c_void,
) -> bool
where
    F: FnMut(MeshTriangleHit),
{
    let ctx = unsafe { &mut *context.cast::<HeightFieldTriangleQueryContext<F>>() };
    ctx.state.invoke(false, || {
        let hit = MeshTriangleHit {
            a: Vec3::from_raw(a),
            b: Vec3::from_raw(b),
            c: Vec3::from_raw(c),
            triangle_index,
        };
        // Native traversal reports both triangles when the cell overlaps.
        let lo = ctx.bounds.lower_bound;
        let hi = ctx.bounds.upper_bound;
        let overlaps = |a: f32, b: f32, c: f32, lower: f32, upper: f32| {
            a.min(b).min(c) <= upper && a.max(b).max(c) >= lower
        };
        if overlaps(a.x, b.x, c.x, lo.x, hi.x)
            && overlaps(a.y, b.y, c.y, lo.y, hi.y)
            && overlaps(a.z, b.z, c.z, lo.z, hi.z)
        {
            (ctx.visitor)(hit);
        }
        true
    })
}

#[derive(Copy, Clone, Debug)]
/// Borrowed view of height-field data owned by another Box3D shape resource.
///
/// This type does not own native storage. It is tied to the `World` borrow that
/// produced it and becomes invalid if the owning shape or resource-backed
/// geometry is destroyed or replaced.
pub struct ShapeHeightField<'a> {
    raw: &'a ffi::b3HeightFieldData,
}

impl<'a> ShapeHeightField<'a> {
    #[inline]
    pub(crate) const fn from_raw(raw: &'a ffi::b3HeightFieldData) -> Self {
        Self { raw }
    }

    #[inline]
    /// Returns the native byte count of the height-field data.
    pub const fn byte_count(&self) -> i32 {
        self.raw.byteCount
    }

    #[inline]
    /// Returns Box3D's stable hash for the height-field data.
    pub const fn hash(&self) -> u64 {
        self.raw.hash
    }

    #[inline]
    /// Returns local bounds before height quantization. See
    /// [`crate::collision::compute_height_field_aabb`] for the quantization margin.
    pub const fn aabb(&self) -> Aabb {
        Aabb::from_raw(self.raw.aabb)
    }

    #[inline]
    /// Returns the minimum sample height.
    pub const fn min_height(&self) -> f32 {
        self.raw.minHeight
    }

    #[inline]
    /// Returns the maximum sample height.
    pub const fn max_height(&self) -> f32 {
        self.raw.maxHeight
    }

    #[inline]
    /// Returns the sample scale used by the height field.
    pub const fn scale(&self) -> Vec3 {
        Vec3::from_raw(self.raw.scale)
    }

    #[inline]
    /// Returns the number of sample columns.
    pub const fn column_count(&self) -> i32 {
        self.raw.columnCount
    }

    #[inline]
    /// Returns the number of sample rows.
    pub const fn row_count(&self) -> i32 {
        self.raw.rowCount
    }

    #[inline]
    /// Returns whether cells use clockwise triangle winding.
    pub const fn clockwise(&self) -> bool {
        self.raw.clockwise != 0
    }

    /// Collects height-field triangles whose bounds overlap an AABB.
    pub fn query_triangles(&self, bounds: Aabb) -> Result<Vec<MeshTriangleHit>> {
        let mut out = Vec::new();
        self.query_triangles_into(bounds, &mut out)?;
        Ok(out)
    }

    /// Writes height-field triangles whose bounds overlap an AABB into `out`.
    pub fn query_triangles_into(&self, bounds: Aabb, out: &mut Vec<MeshTriangleHit>) -> Result<()> {
        callback_state::check_not_in_callback()?;
        crate::core::ffi_vec::replace_by_appending(out, |out| {
            self.visit_triangles(bounds, |hit| out.push(hit))
        })
    }

    /// Visits height-field triangles whose bounds overlap an AABB.
    pub fn visit_triangles<F>(&self, bounds: Aabb, visitor: F) -> Result<()>
    where
        F: FnMut(MeshTriangleHit),
    {
        callback_state::check_not_in_callback()?;
        let Some(clamped) = clamp_height_field_query_bounds(bounds.validate()?, self.raw)? else {
            return Ok(());
        };
        let _call = crate::Foundation::enter_transient_call()?;
        let mut ctx = HeightFieldTriangleQueryContext {
            bounds,
            visitor,
            state: LocalCallbackState::new(),
        };
        unsafe {
            ffi::b3QueryHeightField(
                self.raw,
                clamped.into_raw(),
                Some(height_field_triangle_query_trampoline::<F>),
                (&mut ctx as *mut HeightFieldTriangleQueryContext<_>).cast(),
            );
        }
        ctx.state.drain()
    }
}
