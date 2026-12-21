use super::{BoxHull, Capsule, Compound, HeightField, Hull, MeshData, Sphere};
use crate::core::validation;
use crate::error::{InvalidValueReason, Result};
use crate::types::{Filter, Transform, Vec3};
use boxddd_sys::ffi;
use std::ffi::CString;

#[repr(C)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Copy, Clone, Debug, PartialEq)]
/// Surface properties assigned to a shape or compound child.
pub struct SurfaceMaterial {
    /// Coulomb friction coefficient used by contacts.
    pub friction: f32,
    /// Restitution coefficient used to make contacts bounce.
    pub restitution: f32,
    /// Resistance applied to rolling contacts.
    pub rolling_resistance: f32,
    /// Tangential surface speed used for conveyor-style contacts.
    pub tangent_velocity: Vec3,
    /// User-defined material identifier carried through contact data.
    pub user_material_id: u64,
    /// Optional debug-render color in Box3D's packed color format.
    pub custom_color: u32,
}

impl Default for SurfaceMaterial {
    fn default() -> Self {
        Self {
            friction: 0.6,
            restitution: 0.0,
            rolling_resistance: 0.0,
            tangent_velocity: Vec3::ZERO,
            user_material_id: 0,
            custom_color: 0,
        }
    }
}

impl SurfaceMaterial {
    #[inline]
    /// Converts a raw Box3D surface material into the safe wrapper.
    pub fn from_raw(raw: ffi::b3SurfaceMaterial) -> Self {
        Self {
            friction: raw.friction,
            restitution: raw.restitution,
            rolling_resistance: raw.rollingResistance,
            tangent_velocity: Vec3::from_raw(raw.tangentVelocity),
            user_material_id: raw.userMaterialId,
            custom_color: raw.customColor,
        }
    }

    #[inline]
    /// Converts this material into the raw Box3D representation.
    pub fn into_raw(self) -> ffi::b3SurfaceMaterial {
        ffi::b3SurfaceMaterial {
            friction: self.friction,
            restitution: self.restitution,
            rollingResistance: self.rolling_resistance,
            tangentVelocity: self.tangent_velocity.into_raw(),
            userMaterialId: self.user_material_id,
            customColor: self.custom_color,
            padding: 0,
        }
    }

    /// Validates that material coefficients are finite and non-negative.
    pub fn validate(self) -> Result<()> {
        validation::nonnegative("surface_material.friction", self.friction)?;
        validation::nonnegative("surface_material.restitution", self.restitution)?;
        validation::nonnegative(
            "surface_material.rolling_resistance",
            self.rolling_resistance,
        )?;
        validation::vec3("surface_material.tangent_velocity", self.tangent_velocity)
    }
}

#[derive(Clone, Debug)]
/// Shared construction parameters used when attaching a shape to a body.
pub struct ShapeDef {
    /// Optional UTF-8 debug name copied by Box3D during creation.
    /// Keep names within 255 bytes for replay portability. This Box3D
    /// decoder truncates names longer than 256 bytes, possibly mid-codepoint.
    pub name: Option<String>,
    /// Up to 256 materials addressed by byte-sized triangle or cell indices.
    pub materials: Vec<SurfaceMaterial>,
    /// Material used by convex shapes and as the mesh fallback.
    pub base_material: SurfaceMaterial,
    /// Shape density, usually in kilograms per cubic meter.
    pub density: f32,
    /// Scale applied when the shape is affected by an explosion.
    pub explosion_scale: f32,
    /// Collision filter for contacts and queries.
    pub filter: Filter,
    /// Whether this shape participates in custom filtering callbacks.
    pub enable_custom_filtering: bool,
    /// Whether this shape is a non-solid sensor.
    pub sensor: bool,
    /// Whether sensor overlap events are produced.
    pub enable_sensor_events: bool,
    /// Whether contact begin and end events are produced.
    pub enable_contact_events: bool,
    /// Whether high-speed contact hit events are produced.
    pub enable_hit_events: bool,
    /// Whether pre-solve callbacks are enabled.
    pub enable_pre_solve_events: bool,
    /// Whether static shape creation immediately scans for contacts.
    pub invoke_contact_creation: bool,
    /// Whether creation updates the owning body's mass data.
    pub update_body_mass: bool,
    /// Whether speculative collision is enabled.
    pub enable_speculative_contact: bool,
}

impl ShapeDef {
    pub(crate) fn with_length_units_per_meter(length_units: f32) -> Self {
        Self {
            name: None,
            materials: Vec::new(),
            base_material: SurfaceMaterial::default(),
            density: 1000.0 / (length_units * length_units * length_units),
            explosion_scale: 1.0,
            filter: Filter {
                category_bits: u64::MAX,
                mask_bits: u64::MAX,
                group_index: 0,
            },
            enable_custom_filtering: false,
            sensor: false,
            enable_sensor_events: false,
            enable_contact_events: false,
            enable_hit_events: false,
            enable_pre_solve_events: false,
            invoke_contact_creation: true,
            update_body_mass: true,
            enable_speculative_contact: true,
        }
    }

    /// Returns the collision filter configured for this shape.
    pub const fn filter(&self) -> Filter {
        self.filter
    }

    /// Returns the base surface material configured for this shape.
    pub const fn surface_material(&self) -> SurfaceMaterial {
        self.base_material
    }

    /// Validates numeric fields and nested material data.
    pub fn validate(&self) -> Result<()> {
        self.validate_fields()?;
        if let Some(name) = self.name.as_deref() {
            validation::c_string_value("shape.name", name)?;
        }
        Ok(())
    }
    fn validate_fields(&self) -> Result<()> {
        if self.materials.len() > u8::MAX as usize + 1 {
            return Err(validation::invalid(
                "shape.materials",
                InvalidValueReason::OutOfRange,
            ));
        }
        if let Some(name) = &self.name {
            validation::name_length("shape.name", name.len())?;
        }
        self.base_material.validate()?;
        for material in &self.materials {
            material.validate()?;
        }
        validation::nonnegative("shape.density", self.density)?;
        validation::finite("shape.explosion_scale", self.explosion_scale)
    }

    pub(crate) fn prepare(
        &self,
        material_usage: ShapeMaterialUsage,
    ) -> Result<PreparedShapeDef<'_>> {
        self.validate_fields()?;
        let name = validation::optional_c_string("shape.name", self.name.as_deref())?;
        let materials = match material_usage {
            ShapeMaterialUsage::BaseOnly => Vec::new(),
            ShapeMaterialUsage::PerTriangle => self
                .materials
                .iter()
                .copied()
                .map(SurfaceMaterial::into_raw)
                .collect(),
        };
        Ok(PreparedShapeDef {
            def: self,
            name,
            materials,
        })
    }
}

#[derive(Copy, Clone, Debug)]
pub(crate) enum ShapeMaterialUsage {
    BaseOnly,
    PerTriangle,
}

pub(crate) struct PreparedShapeDef<'a> {
    def: &'a ShapeDef,
    name: Option<CString>,
    materials: Vec<ffi::b3SurfaceMaterial>,
}

impl PreparedShapeDef<'_> {
    pub(crate) fn update_body_mass(&self) -> bool {
        self.def.update_body_mass
    }

    pub(crate) fn create_sphere(self, body: ffi::b3BodyId, sphere: &Sphere) -> ffi::b3ShapeId {
        self.invoke(|raw| unsafe { ffi::b3CreateSphereShape(body, raw, sphere.raw()) })
    }

    pub(crate) fn create_box_hull(self, body: ffi::b3BodyId, hull: &BoxHull) -> ffi::b3ShapeId {
        self.invoke(|raw| unsafe { ffi::b3CreateHullShape(body, raw, hull.hull_data()) })
    }

    pub(crate) fn create_capsule(self, body: ffi::b3BodyId, capsule: &Capsule) -> ffi::b3ShapeId {
        self.invoke(|raw| unsafe { ffi::b3CreateCapsuleShape(body, raw, capsule.raw()) })
    }

    pub(crate) fn create_hull(self, body: ffi::b3BodyId, hull: &Hull) -> ffi::b3ShapeId {
        self.invoke(|raw| unsafe { ffi::b3CreateHullShape(body, raw, hull.as_ptr()) })
    }

    pub(crate) fn create_transformed_hull(
        self,
        body: ffi::b3BodyId,
        hull: &Hull,
        transform: Transform,
        scale: Vec3,
    ) -> ffi::b3ShapeId {
        self.invoke(|raw| unsafe {
            ffi::b3CreateTransformedHullShape(
                body,
                raw,
                hull.as_ptr(),
                transform.into_raw(),
                scale.into_raw(),
            )
        })
    }

    pub(crate) fn create_mesh(
        self,
        body: ffi::b3BodyId,
        mesh: &MeshData,
        scale: Vec3,
    ) -> ffi::b3ShapeId {
        self.invoke(|raw| unsafe {
            ffi::b3CreateMeshShape(body, raw, mesh.as_ptr(), scale.into_raw())
        })
    }

    pub(crate) fn create_height_field(
        self,
        body: ffi::b3BodyId,
        height_field: &HeightField,
    ) -> ffi::b3ShapeId {
        self.invoke(|raw| unsafe {
            ffi::b3CreateHeightFieldShape(body, raw, height_field.as_ptr())
        })
    }

    pub(crate) fn create_compound(
        self,
        body: ffi::b3BodyId,
        compound: &Compound,
    ) -> ffi::b3ShapeId {
        self.invoke(|raw| unsafe { ffi::b3CreateBakedCompoundShape(body, raw, compound.as_ptr()) })
    }

    fn invoke(
        mut self,
        create: impl FnOnce(&mut ffi::b3ShapeDef) -> ffi::b3ShapeId,
    ) -> ffi::b3ShapeId {
        let mut raw = unsafe { ffi::b3DefaultShapeDef() };
        raw.name = self
            .name
            .as_ref()
            .map_or(std::ptr::null(), |name| name.as_ptr());
        raw.userData = std::ptr::null_mut();
        raw.materials = if self.materials.is_empty() {
            std::ptr::null_mut()
        } else {
            self.materials.as_mut_ptr()
        };
        raw.materialCount = i32::try_from(self.materials.len())
            .expect("validated shape material count no longer fits in i32");
        raw.baseMaterial = self.def.base_material.into_raw();
        raw.density = self.def.density;
        raw.explosionScale = self.def.explosion_scale;
        raw.filter = self.def.filter.into_raw();
        raw.enableCustomFiltering = self.def.enable_custom_filtering;
        raw.isSensor = self.def.sensor;
        raw.enableSensorEvents = self.def.enable_sensor_events;
        raw.enableContactEvents = self.def.enable_contact_events;
        raw.enableHitEvents = self.def.enable_hit_events;
        raw.enablePreSolveEvents = self.def.enable_pre_solve_events;
        raw.invokeContactCreation = self.def.invoke_contact_creation;
        raw.updateBodyMass = self.def.update_body_mass;
        raw.enableSpeculativeContact = self.def.enable_speculative_contact;
        create(&mut raw)
    }
}

#[derive(Clone, Debug)]
/// Builder for `ShapeDef`.
pub struct ShapeDefBuilder {
    def: ShapeDef,
}

impl ShapeDefBuilder {
    pub(crate) fn from_def(def: ShapeDef) -> Self {
        Self { def }
    }

    #[inline]
    /// Sets the shape density used for mass properties.
    pub fn density(mut self, density: f32) -> Self {
        self.def.density = density;
        self
    }

    #[inline]
    /// Sets the base material friction coefficient.
    pub fn friction(mut self, friction: f32) -> Self {
        self.def.base_material.friction = friction;
        self
    }

    #[inline]
    /// Sets the base material restitution coefficient.
    pub fn restitution(mut self, restitution: f32) -> Self {
        self.def.base_material.restitution = restitution;
        self
    }

    #[inline]
    /// Sets the collision filter.
    pub fn filter(mut self, filter: Filter) -> Self {
        self.def.filter = filter;
        self
    }

    #[inline]
    /// Replaces the complete base surface material.
    pub fn surface_material(mut self, material: SurfaceMaterial) -> Self {
        self.def.base_material = material;
        self
    }

    #[inline]
    /// Sets the user material id on the base surface material.
    pub fn user_material_id(mut self, user_material_id: u64) -> Self {
        self.def.base_material.user_material_id = user_material_id;
        self
    }

    #[inline]
    /// Marks the shape as a sensor instead of a solid collider.
    pub fn sensor(mut self, is_sensor: bool) -> Self {
        self.def.sensor = is_sensor;
        self
    }

    #[inline]
    /// Enables begin/end sensor overlap events for this shape.
    pub fn enable_sensor_events(mut self, enabled: bool) -> Self {
        self.def.enable_sensor_events = enabled;
        self
    }

    #[inline]
    /// Enables contact begin/end events for this shape.
    pub fn enable_contact_events(mut self, enabled: bool) -> Self {
        self.def.enable_contact_events = enabled;
        self
    }

    #[inline]
    /// Enables high-speed hit events for this shape.
    pub fn enable_hit_events(mut self, enabled: bool) -> Self {
        self.def.enable_hit_events = enabled;
        self
    }

    #[inline]
    /// Enables pre-solve callbacks for this shape.
    pub fn enable_pre_solve_events(mut self, enabled: bool) -> Self {
        self.def.enable_pre_solve_events = enabled;
        self
    }

    #[inline]
    /// Enables custom filtering callbacks for this shape.
    pub fn enable_custom_filtering(mut self, enabled: bool) -> Self {
        self.def.enable_custom_filtering = enabled;
        self
    }

    /// Sets the optional UTF-8 debug name.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.def.name = Some(name.into());
        self
    }

    /// Sets materials copied for per-triangle mesh use.
    pub fn materials(mut self, materials: impl IntoIterator<Item = SurfaceMaterial>) -> Self {
        self.def.materials = materials.into_iter().collect();
        self
    }

    /// Sets the explosion impulse scale.
    pub fn explosion_scale(mut self, scale: f32) -> Self {
        self.def.explosion_scale = scale;
        self
    }

    /// Controls whether static creation immediately scans for contacts.
    pub fn invoke_contact_creation(mut self, enabled: bool) -> Self {
        self.def.invoke_contact_creation = enabled;
        self
    }

    /// Controls whether creation updates the owning body's mass data.
    pub fn update_body_mass(mut self, enabled: bool) -> Self {
        self.def.update_body_mass = enabled;
        self
    }

    /// Enables or disables speculative contact generation.
    pub fn enable_speculative_contact(mut self, enabled: bool) -> Self {
        self.def.enable_speculative_contact = enabled;
        self
    }

    #[inline]
    /// Returns a mutable shape definition. Validation runs when it is used.
    pub fn build(self) -> ShapeDef {
        self.def
    }
}

#[cfg(test)]
mod prepared_definition_tests {
    use super::*;

    #[test]
    fn prepared_shape_exposes_only_complete_native_create_operations() {
        let _: fn(PreparedShapeDef<'static>, ffi::b3BodyId, &'static Sphere) -> ffi::b3ShapeId =
            PreparedShapeDef::create_sphere;
        let _: fn(
            PreparedShapeDef<'static>,
            ffi::b3BodyId,
            &'static MeshData,
            Vec3,
        ) -> ffi::b3ShapeId = PreparedShapeDef::create_mesh;
    }
}
