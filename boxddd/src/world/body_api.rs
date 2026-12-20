use super::convex::MassChange;
use super::*;
use crate::collision::{
    ShapeCastInput, ShapeProxy, normalize_ray, restore_ray_fraction, unit_shape_cast,
};
use crate::error::InvalidValueReason;
use crate::query::{BodyCastHit, BodyClosestPoint, MoverPlane, QueryFilter};
use crate::types::{Transform, vec3_cross, vec3_dot};

const INITIAL_BODY_MOVER_PLANE_CAPACITY: usize = 4;
const MAX_BODY_MOVER_PLANE_CAPACITY: usize = 64;

/// First impact between a moving capsule and a swept body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyToiHit {
    pub point: Pos,
    pub normal: Vec3,
    pub fraction: f32,
    pub shape_id: ShapeId,
}
impl World {
    pub fn set_body_safety_factor(&mut self, body_id: BodyId, factor: f32) -> Result<()> {
        let _call = self.enter_body_call(body_id)?;
        validation::nonnegative("body.safety_factor", factor)?;
        unsafe { ffi::b3Body_SetSafetyFactor(body_id.into_raw(), factor) };
        Ok(())
    }
    pub fn body_safety_factor(&self, body_id: BodyId) -> Result<f32> {
        let _call = self.enter_body_call(body_id)?;
        Ok(unsafe { ffi::b3Body_GetSafetyFactor(body_id.into_raw()) })
    }

    pub fn body_is_fixed_rotation(&self, body_id: BodyId) -> Result<bool> {
        let _call = self.enter_body_call(body_id)?;
        Ok(unsafe { ffi::b3Body_IsFixedRotation(body_id.into_raw()) })
    }
    pub fn set_body_fixed_rotation(&mut self, body_id: BodyId, fixed: bool) -> Result<()> {
        let _call = self.enter_body_call(body_id)?;
        unsafe { ffi::b3Body_SetFixedRotation(body_id.into_raw(), fixed) };
        Ok(())
    }
    #[allow(clippy::too_many_arguments)]
    pub fn body_time_of_impact_mover(
        &self,
        body_id: BodyId,
        origin: impl Into<Pos>,
        mover: &Capsule,
        translation: impl Into<Vec3>,
        filter: QueryFilter,
        start: WorldTransform,
        end: WorldTransform,
    ) -> Result<Option<BodyToiHit>> {
        let _call = self.enter_body_call(body_id)?;
        let origin = origin.into().validate()?;
        let translation = validation::rotatable_vec3("body.mover.translation", translation.into())?;
        mover.validate()?;
        relative_query_transform(start, origin)?;
        relative_query_transform(end, origin)?;
        let hit = unsafe {
            ffi::b3Body_TimeOfImpactMover(
                body_id.into_raw(),
                origin.into_raw(),
                mover.raw(),
                translation.into_raw(),
                filter.raw(),
                start.into_raw(),
                end.into_raw(),
            )
        };
        if hit.shapeId.index1 == 0 {
            return Ok(None);
        }
        Ok(Some(BodyToiHit {
            point: Pos::from_raw(hit.point),
            normal: Vec3::from_raw(hit.normal),
            fraction: hit.fraction,
            shape_id: self.state().storage.resolve_shape(hit.shapeId)?,
        }))
    }

    /// Tries to return the body origin in world coordinates.
    #[inline]
    pub fn body_position(&self, body_id: BodyId) -> Result<Pos> {
        let _call = self.enter_body_call(body_id)?;
        Ok(Pos::from_raw(unsafe {
            ffi::b3Body_GetPosition(body_id.into_raw())
        }))
    }

    /// Tries to return the body rotation.
    #[inline]
    pub fn body_rotation(&self, body_id: BodyId) -> Result<Quat> {
        let _call = self.enter_body_call(body_id)?;
        Ok(Quat::from_raw(unsafe {
            ffi::b3Body_GetRotation(body_id.into_raw())
        }))
    }

    /// Tries to return the body transform.
    #[inline]
    pub fn body_transform(&self, body_id: BodyId) -> Result<WorldTransform> {
        let _call = self.enter_body_call(body_id)?;
        Ok(WorldTransform::from_raw(unsafe {
            ffi::b3Body_GetTransform(body_id.into_raw())
        }))
    }

    /// Tries to destroy a body and its attached shapes.
    pub fn destroy_body(&mut self, body_id: BodyId) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let next_contact_epoch = self.state().storage.prepare_contact_turnover()?;
        let cascade = self.state().storage.prepare_body_cascade(body_id)?;
        {
            let _call = self.enter_body_call(body_id)?;
            unsafe { ffi::b3DestroyBody(body_id.into_raw()) };
            self.state_mut()
                .storage
                .finish_contact_turnover(next_contact_epoch);
        }
        self.state_mut()
            .storage
            .finish_body_cascade(body_id, cascade);
        Ok(())
    }

    /// Tries to return the body type.
    pub fn body_type(&self, body_id: BodyId) -> Result<BodyType> {
        let _call = self.enter_body_call(body_id)?;
        BodyType::from_raw(unsafe { ffi::b3Body_GetType(body_id.into_raw()) })
            .ok_or(Error::NativeFailure)
    }

    /// Tries to set the body type.
    pub fn set_body_type(&mut self, body_id: BodyId, body_type: BodyType) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let next_contact_epoch = self.state().storage.prepare_contact_turnover()?;
        let _call = self.enter_body_call(body_id)?;
        let changed = unsafe { ffi::b3Body_GetType(body_id.into_raw()) } != body_type.into_raw();
        if changed && body_type != BodyType::Static {
            for shape_id in self.state().storage.attached_shapes(body_id)? {
                self.attached_convex(shape_id)?.validate_rotation()?;
            }
            if body_type == BodyType::Dynamic {
                self.validate_mass_budget(body_id, MassChange::Recompute)?;
            }
        }
        unsafe { ffi::b3Body_SetType(body_id.into_raw(), body_type.into_raw()) };
        if changed {
            self.state_mut().storage.mass_from_shapes(body_id);
        }
        self.state_mut()
            .storage
            .finish_contact_turnover(next_contact_epoch);
        drop(_call);
        Ok(())
    }

    /// Sets the body name. Keep it within 255 bytes for replay portability.
    /// This Box3D decoder truncates names longer than 256 bytes.
    pub fn set_body_name(&mut self, body_id: BodyId, name: impl Into<Vec<u8>>) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let name = name.into();
        validation::name_length("body.name", name.len())?;
        let name = CString::new(name)
            .map_err(|_| validation::invalid("body.name", InvalidValueReason::InteriorNul))?;
        let _call = self.enter_body_call(body_id)?;
        unsafe { ffi::b3Body_SetName(body_id.into_raw(), name.as_ptr()) };
        Ok(())
    }

    /// Tries to return the body name, if one is set.
    pub fn body_name(&self, body_id: BodyId) -> Result<Option<String>> {
        let _call = self.enter_body_call(body_id)?;
        let ptr = unsafe { ffi::b3Body_GetName(body_id.into_raw()) };
        if ptr.is_null() {
            Ok(None)
        } else {
            Ok(Some(
                unsafe { CStr::from_ptr(ptr) }
                    .to_string_lossy()
                    .into_owned(),
            ))
        }
    }

    /// Tries to allow or disallow high angular velocity for an axially symmetric body.
    pub fn set_body_fast_rotation_allowed(&mut self, body_id: BodyId, allowed: bool) -> Result<()> {
        let _call = self.enter_body_call(body_id)?;
        unsafe { ffi::b3Body_AllowFastRotation(body_id.into_raw(), allowed) };
        Ok(())
    }

    /// Tries to return whether high angular velocity is allowed for a body.
    pub fn body_fast_rotation_allowed(&self, body_id: BodyId) -> Result<bool> {
        let _call = self.enter_body_call(body_id)?;
        Ok(unsafe { ffi::b3Body_IsFastRotationAllowed(body_id.into_raw()) })
    }

    /// Tries to set the body position and rotation.
    pub fn set_body_transform(
        &mut self,
        body_id: BodyId,
        position: impl Into<Pos>,
        rotation: Quat,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let position = position.into().validate()?;
        rotation.validate()?;
        let _call = self.enter_body_call(body_id)?;
        let transform = WorldTransform::new(position, rotation);
        let local_center =
            Vec3::from_raw(unsafe { ffi::b3Body_GetLocalCenter(body_id.into_raw()) });
        validate_world_center_budget(transform, local_center, "body.transform")?;
        let transform = transform.into_raw();
        for shape in self.state().storage.attached_shapes(body_id)? {
            shape_api::validate_attached_shape(shape, transform)?;
        }
        unsafe {
            ffi::b3Body_SetTransform(body_id.into_raw(), position.into_raw(), rotation.into_raw())
        };
        Ok(())
    }

    /// Tries to set a target transform for kinematic-style movement.
    pub fn set_body_target_transform(
        &mut self,
        body_id: BodyId,
        target: WorldTransform,
        time_step: f32,
        wake: bool,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        validation::position("body.target_transform.position", target.p)?;
        validation::quaternion("body.target_transform.rotation", target.q)?;
        validation::positive("body.target_transform.time_step", time_step)?;
        let _call = self.enter_body_call(body_id)?;
        validate_target_velocities(body_id.into_raw(), target, time_step)?;
        unsafe {
            ffi::b3Body_SetTargetTransform(body_id.into_raw(), target.into_raw(), time_step, wake)
        };
        Ok(())
    }

    /// Tries to transform a world-space point into body-local coordinates.
    pub fn body_local_point(&self, body_id: BodyId, world_point: impl Into<Pos>) -> Result<Vec3> {
        callback_state::check_not_in_callback()?;
        let world_point = world_point.into().validate()?;
        let _call = self.enter_body_call(body_id)?;
        Ok(Vec3::from_raw(unsafe {
            ffi::b3Body_GetLocalPoint(body_id.into_raw(), world_point.into_raw())
        }))
    }

    /// Tries to transform a body-local point into world coordinates.
    pub fn body_world_point(&self, body_id: BodyId, local_point: impl Into<Vec3>) -> Result<Pos> {
        callback_state::check_not_in_callback()?;
        let local_point = local_point.into().validate()?;
        let _call = self.enter_body_call(body_id)?;
        Ok(Pos::from_raw(unsafe {
            ffi::b3Body_GetWorldPoint(body_id.into_raw(), local_point.into_raw())
        }))
    }

    /// Tries to transform a world-space vector into body-local coordinates.
    pub fn body_local_vector(
        &self,
        body_id: BodyId,
        world_vector: impl Into<Vec3>,
    ) -> Result<Vec3> {
        callback_state::check_not_in_callback()?;
        let world_vector = world_vector.into().validate()?;
        let _call = self.enter_body_call(body_id)?;
        Ok(Vec3::from_raw(unsafe {
            ffi::b3Body_GetLocalVector(body_id.into_raw(), world_vector.into_raw())
        }))
    }

    /// Tries to transform a body-local vector into world coordinates.
    pub fn body_world_vector(
        &self,
        body_id: BodyId,
        local_vector: impl Into<Vec3>,
    ) -> Result<Vec3> {
        callback_state::check_not_in_callback()?;
        let local_vector = local_vector.into().validate()?;
        let _call = self.enter_body_call(body_id)?;
        Ok(Vec3::from_raw(unsafe {
            ffi::b3Body_GetWorldVector(body_id.into_raw(), local_vector.into_raw())
        }))
    }

    /// Tries to return the velocity of a body-local point.
    pub fn body_local_point_velocity(
        &self,
        body_id: BodyId,
        local_point: impl Into<Vec3>,
    ) -> Result<Vec3> {
        callback_state::check_not_in_callback()?;
        let local_point = local_point.into().validate()?;
        let _call = self.enter_body_call(body_id)?;
        Ok(Vec3::from_raw(unsafe {
            ffi::b3Body_GetLocalPointVelocity(body_id.into_raw(), local_point.into_raw())
        }))
    }

    /// Tries to return the velocity of a world-space point on the body.
    pub fn body_world_point_velocity(
        &self,
        body_id: BodyId,
        world_point: impl Into<Pos>,
    ) -> Result<Vec3> {
        callback_state::check_not_in_callback()?;
        let world_point = world_point.into().validate()?;
        let _call = self.enter_body_call(body_id)?;
        Ok(Vec3::from_raw(unsafe {
            ffi::b3Body_GetWorldPointVelocity(body_id.into_raw(), world_point.into_raw())
        }))
    }

    /// Tries to return the body's linear velocity.
    pub fn body_linear_velocity(&self, body_id: BodyId) -> Result<Vec3> {
        let _call = self.enter_body_call(body_id)?;
        Ok(Vec3::from_raw(unsafe {
            ffi::b3Body_GetLinearVelocity(body_id.into_raw())
        }))
    }

    /// Tries to set the body's linear velocity.
    pub fn set_body_linear_velocity(
        &mut self,
        body_id: BodyId,
        velocity: impl Into<Vec3>,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let velocity = velocity.into().validate()?;
        let _call = self.enter_body_call(body_id)?;
        unsafe { ffi::b3Body_SetLinearVelocity(body_id.into_raw(), velocity.into_raw()) };
        Ok(())
    }

    /// Tries to return the body's angular velocity.
    pub fn body_angular_velocity(&self, body_id: BodyId) -> Result<Vec3> {
        let _call = self.enter_body_call(body_id)?;
        Ok(Vec3::from_raw(unsafe {
            ffi::b3Body_GetAngularVelocity(body_id.into_raw())
        }))
    }

    /// Tries to set the body's angular velocity.
    pub fn set_body_angular_velocity(
        &mut self,
        body_id: BodyId,
        velocity: impl Into<Vec3>,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let velocity = velocity.into().validate()?;
        let _call = self.enter_body_call(body_id)?;
        unsafe { ffi::b3Body_SetAngularVelocity(body_id.into_raw(), velocity.into_raw()) };
        Ok(())
    }

    /// Tries to apply a force at a world-space point.
    pub fn apply_force(
        &mut self,
        body_id: BodyId,
        force: impl Into<Vec3>,
        point: impl Into<Pos>,
        wake: bool,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let force = force.into().validate()?;
        let point = point.into().validate()?;
        let _call = self.enter_body_call(body_id)?;
        let raw = body_id.into_raw();
        if receives_load(raw, wake) {
            validate_force(raw, force)?;
            validate_torque(raw, moment_at_point(raw, point, force)?)?;
        }
        unsafe { ffi::b3Body_ApplyForce(raw, force.into_raw(), point.into_raw(), wake) };
        Ok(())
    }

    /// Tries to apply a force at the body's center of mass.
    pub fn apply_force_to_center(
        &mut self,
        body_id: BodyId,
        force: impl Into<Vec3>,
        wake: bool,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let force = force.into().validate()?;
        let _call = self.enter_body_call(body_id)?;
        let raw = body_id.into_raw();
        if receives_load(raw, wake) {
            validate_force(raw, force)?;
        }
        unsafe { ffi::b3Body_ApplyForceToCenter(raw, force.into_raw(), wake) };
        Ok(())
    }

    /// Tries to apply a torque to the body.
    pub fn apply_torque(
        &mut self,
        body_id: BodyId,
        torque: impl Into<Vec3>,
        wake: bool,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let torque = torque.into().validate()?;
        let _call = self.enter_body_call(body_id)?;
        let raw = body_id.into_raw();
        if receives_load(raw, wake) {
            validate_torque(raw, torque)?;
        }
        unsafe { ffi::b3Body_ApplyTorque(raw, torque.into_raw(), wake) };
        Ok(())
    }

    /// Tries to apply a linear impulse at a world-space point.
    pub fn apply_linear_impulse(
        &mut self,
        body_id: BodyId,
        impulse: impl Into<Vec3>,
        point: impl Into<Pos>,
        wake: bool,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let impulse = impulse.into().validate()?;
        let point = point.into().validate()?;
        let _call = self.enter_body_call(body_id)?;
        let raw = body_id.into_raw();
        validate_linear_impulse(raw, impulse, Some(point), wake)?;
        unsafe { ffi::b3Body_ApplyLinearImpulse(raw, impulse.into_raw(), point.into_raw(), wake) };
        Ok(())
    }

    /// Tries to apply a linear impulse at the body's center of mass.
    pub fn apply_linear_impulse_to_center(
        &mut self,
        body_id: BodyId,
        impulse: impl Into<Vec3>,
        wake: bool,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let impulse = impulse.into().validate()?;
        let _call = self.enter_body_call(body_id)?;
        let raw = body_id.into_raw();
        validate_linear_impulse(raw, impulse, None, wake)?;
        unsafe { ffi::b3Body_ApplyLinearImpulseToCenter(raw, impulse.into_raw(), wake) };
        Ok(())
    }

    /// Tries to apply an angular impulse to the body.
    pub fn apply_angular_impulse(
        &mut self,
        body_id: BodyId,
        impulse: impl Into<Vec3>,
        wake: bool,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let impulse = impulse.into().validate()?;
        let _call = self.enter_body_call(body_id)?;
        let raw = body_id.into_raw();
        if receives_load(raw, wake) {
            validate_angular_impulse(raw, impulse)?;
        }
        unsafe { ffi::b3Body_ApplyAngularImpulse(raw, impulse.into_raw(), wake) };
        Ok(())
    }

    /// Tries to return the body mass.
    pub fn body_mass(&self, body_id: BodyId) -> Result<f32> {
        let _call = self.enter_body_call(body_id)?;
        Ok(unsafe { ffi::b3Body_GetMass(body_id.into_raw()) })
    }

    /// Tries to return the local rotational inertia tensor.
    pub fn body_local_rotational_inertia(&self, body_id: BodyId) -> Result<Matrix3> {
        let _call = self.enter_body_call(body_id)?;
        Ok(Matrix3::from_raw(unsafe {
            ffi::b3Body_GetLocalRotationalInertia(body_id.into_raw())
        }))
    }

    /// Tries to return the inverse mass.
    pub fn body_inverse_mass(&self, body_id: BodyId) -> Result<f32> {
        let _call = self.enter_body_call(body_id)?;
        Ok(unsafe { ffi::b3Body_GetInverseMass(body_id.into_raw()) })
    }

    /// Tries to return the world inverse rotational inertia tensor.
    pub fn body_world_inverse_rotational_inertia(&self, body_id: BodyId) -> Result<Matrix3> {
        let _call = self.enter_body_call(body_id)?;
        Ok(Matrix3::from_raw(unsafe {
            ffi::b3Body_GetWorldInverseRotationalInertia(body_id.into_raw())
        }))
    }

    /// Tries to return the local center of mass.
    pub fn body_local_center_of_mass(&self, body_id: BodyId) -> Result<Vec3> {
        let _call = self.enter_body_call(body_id)?;
        Ok(Vec3::from_raw(unsafe {
            ffi::b3Body_GetLocalCenter(body_id.into_raw())
        }))
    }

    /// Tries to return the world center of mass.
    pub fn body_world_center_of_mass(&self, body_id: BodyId) -> Result<Pos> {
        let _call = self.enter_body_call(body_id)?;
        Ok(Pos::from_raw(unsafe {
            ffi::b3Body_GetWorldCenter(body_id.into_raw())
        }))
    }

    /// Tries to return the full body mass data.
    pub fn body_mass_data(&self, body_id: BodyId) -> Result<MassData> {
        let _call = self.enter_body_call(body_id)?;
        Ok(MassData::from_raw(unsafe {
            ffi::b3Body_GetMassData(body_id.into_raw())
        }))
    }

    /// Overrides mass data for a dynamic body only.
    /// Static and kinematic bodies always have zero inverse mass and inverse inertia.
    pub fn set_body_mass_data(&mut self, body_id: BodyId, mass_data: MassData) -> Result<()> {
        callback_state::check_not_in_callback()?;
        mass_data.validate()?;
        let _call = self.enter_body_call(body_id)?;
        if unsafe { ffi::b3Body_GetType(body_id.into_raw()) } != BodyType::Dynamic.into_raw() {
            return Err(validation::invalid(
                "body.type",
                InvalidValueReason::InvalidCombination,
            ));
        }
        validate_mass_center_velocity_shift(body_id.into_raw(), mass_data.center)?;
        let storage = &mut self.state_mut().storage;
        storage
            .explicit_mass_bodies
            .try_reserve(1)
            .map_err(|_| Error::AllocationFailed)?;
        unsafe { ffi::b3Body_SetMassData(body_id.into_raw(), mass_data.into_raw()) };
        storage.dirty_mass_bodies.remove(&body_id);
        storage.explicit_mass_bodies.insert(body_id);
        Ok(())
    }

    /// Tries to recompute body mass from attached shapes.
    pub fn apply_mass_from_shapes(&mut self, body_id: BodyId) -> Result<()> {
        let _call = self.enter_body_call(body_id)?;
        if unsafe { ffi::b3Body_GetType(body_id.into_raw()) } == BodyType::Dynamic.into_raw() {
            self.validate_mass_budget(body_id, MassChange::Recompute)?;
        }
        unsafe { ffi::b3Body_ApplyMassFromShapes(body_id.into_raw()) };
        self.state_mut().storage.mass_from_shapes(body_id);
        Ok(())
    }

    /// Tries to set the body's linear damping.
    pub fn set_body_linear_damping(&mut self, body_id: BodyId, damping: f32) -> Result<()> {
        callback_state::check_not_in_callback()?;
        validation::nonnegative("body.linear_damping", damping)?;
        let _call = self.enter_body_call(body_id)?;
        unsafe { ffi::b3Body_SetLinearDamping(body_id.into_raw(), damping) };
        Ok(())
    }

    /// Tries to return the body's linear damping.
    pub fn body_linear_damping(&self, body_id: BodyId) -> Result<f32> {
        let _call = self.enter_body_call(body_id)?;
        Ok(unsafe { ffi::b3Body_GetLinearDamping(body_id.into_raw()) })
    }

    /// Tries to set the body's angular damping.
    pub fn set_body_angular_damping(&mut self, body_id: BodyId, damping: f32) -> Result<()> {
        callback_state::check_not_in_callback()?;
        validation::nonnegative("body.angular_damping", damping)?;
        let _call = self.enter_body_call(body_id)?;
        unsafe { ffi::b3Body_SetAngularDamping(body_id.into_raw(), damping) };
        Ok(())
    }

    /// Tries to return the body's angular damping.
    pub fn body_angular_damping(&self, body_id: BodyId) -> Result<f32> {
        let _call = self.enter_body_call(body_id)?;
        Ok(unsafe { ffi::b3Body_GetAngularDamping(body_id.into_raw()) })
    }

    /// Tries to set the body's gravity scale.
    pub fn set_body_gravity_scale(&mut self, body_id: BodyId, scale: f32) -> Result<()> {
        callback_state::check_not_in_callback()?;
        validation::finite("body.gravity_scale", scale)?;
        let _call = self.enter_body_call(body_id)?;
        unsafe { ffi::b3Body_SetGravityScale(body_id.into_raw(), scale) };
        Ok(())
    }

    /// Tries to return the body's gravity scale.
    pub fn body_gravity_scale(&self, body_id: BodyId) -> Result<f32> {
        let _call = self.enter_body_call(body_id)?;
        Ok(unsafe { ffi::b3Body_GetGravityScale(body_id.into_raw()) })
    }

    /// Tries to return whether the body is awake.
    pub fn body_awake(&self, body_id: BodyId) -> Result<bool> {
        let _call = self.enter_body_call(body_id)?;
        Ok(unsafe { ffi::b3Body_IsAwake(body_id.into_raw()) })
    }

    /// Tries to wake or sleep the body.
    pub fn set_body_awake(&mut self, body_id: BodyId, awake: bool) -> Result<()> {
        let _call = self.enter_body_call(body_id)?;
        unsafe { ffi::b3Body_SetAwake(body_id.into_raw(), awake) };
        Ok(())
    }

    /// Tries to enable or disable sleeping for the body.
    pub fn enable_body_sleep(&mut self, body_id: BodyId, enabled: bool) -> Result<()> {
        let _call = self.enter_body_call(body_id)?;
        unsafe { ffi::b3Body_EnableSleep(body_id.into_raw(), enabled) };
        Ok(())
    }

    /// Tries to return whether sleeping is enabled for the body.
    pub fn body_sleep_enabled(&self, body_id: BodyId) -> Result<bool> {
        let _call = self.enter_body_call(body_id)?;
        Ok(unsafe { ffi::b3Body_IsSleepEnabled(body_id.into_raw()) })
    }

    /// Tries to set the body's sleep speed threshold.
    pub fn set_body_sleep_threshold(&mut self, body_id: BodyId, threshold: f32) -> Result<()> {
        callback_state::check_not_in_callback()?;
        validation::nonnegative("body.sleep_threshold", threshold)?;
        let _call = self.enter_body_call(body_id)?;
        unsafe { ffi::b3Body_SetSleepThreshold(body_id.into_raw(), threshold) };
        Ok(())
    }

    /// Tries to return the body's sleep speed threshold.
    pub fn body_sleep_threshold(&self, body_id: BodyId) -> Result<f32> {
        let _call = self.enter_body_call(body_id)?;
        Ok(unsafe { ffi::b3Body_GetSleepThreshold(body_id.into_raw()) })
    }

    /// Tries to return whether the body is enabled in the simulation.
    pub fn body_enabled(&self, body_id: BodyId) -> Result<bool> {
        let _call = self.enter_body_call(body_id)?;
        Ok(unsafe { ffi::b3Body_IsEnabled(body_id.into_raw()) })
    }

    /// Tries to enable the body in the simulation.
    pub fn enable_body(&mut self, body_id: BodyId) -> Result<()> {
        let _call = self.enter_body_call(body_id)?;
        unsafe { ffi::b3Body_Enable(body_id.into_raw()) };
        Ok(())
    }

    /// Tries to disable the body in the simulation.
    pub fn disable_body(&mut self, body_id: BodyId) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let next_contact_epoch = self.state().storage.prepare_contact_turnover()?;
        let _call = self.enter_body_call(body_id)?;
        unsafe { ffi::b3Body_Disable(body_id.into_raw()) };
        self.finish_contact_turnover(next_contact_epoch);
        drop(_call);
        Ok(())
    }

    /// Tries to set whether the body uses bullet-style continuous collision.
    pub fn set_body_bullet(&mut self, body_id: BodyId, bullet: bool) -> Result<()> {
        let _call = self.enter_body_call(body_id)?;
        unsafe { ffi::b3Body_SetBullet(body_id.into_raw(), bullet) };
        Ok(())
    }

    /// Tries to return whether the body uses bullet-style continuous collision.
    pub fn body_bullet(&self, body_id: BodyId) -> Result<bool> {
        let _call = self.enter_body_call(body_id)?;
        Ok(unsafe { ffi::b3Body_IsBullet(body_id.into_raw()) })
    }

    /// Sets recycling for newly created contacts. Existing contacts keep their original flags.
    pub fn enable_body_contact_recycling(&mut self, body_id: BodyId, enabled: bool) -> Result<()> {
        let _call = self.enter_body_call(body_id)?;
        unsafe { ffi::b3Body_EnableContactRecycling(body_id.into_raw(), enabled) };
        Ok(())
    }

    /// Tries to return whether contact recycling is enabled for the body.
    pub fn body_contact_recycling_enabled(&self, body_id: BodyId) -> Result<bool> {
        let _call = self.enter_body_call(body_id)?;
        Ok(unsafe { ffi::b3Body_IsContactRecyclingEnabled(body_id.into_raw()) })
    }

    /// Tries to enable or disable hit events for the body.
    pub fn enable_body_hit_events(&mut self, body_id: BodyId, enabled: bool) -> Result<()> {
        let _call = self.enter_body_call(body_id)?;
        unsafe { ffi::b3Body_EnableHitEvents(body_id.into_raw(), enabled) };
        Ok(())
    }

    /// Tries to compute the body AABB from its attached shapes.
    pub fn body_aabb(&self, body_id: BodyId) -> Result<Aabb> {
        let _call = self.enter_body_call(body_id)?;
        Ok(Aabb::from_raw(unsafe {
            ffi::b3Body_ComputeAABB(body_id.into_raw())
        }))
    }

    /// Finds the closest point on the core geometry of attached convex shapes.
    /// Box3D uses `useRadii = false`, so spheres contribute their centers and
    /// capsules their axis segments. Meshes, height fields and compounds are
    /// ignored. Returns an error if there is no sphere, capsule or hull.
    pub fn body_closest_point(
        &self,
        body_id: BodyId,
        target: impl Into<Vec3>,
    ) -> Result<BodyClosestPoint> {
        callback_state::check_not_in_callback()?;
        let target = target.into().validate()?;
        let mut point = Vec3::ZERO.into_raw();
        let _call = self.enter_body_call(body_id)?;
        let mut convex = false;
        for shape in self.state().storage.attached_shapes(body_id)? {
            if matches!(
                shape_api::native_shape_type(shape)?,
                ShapeType::Sphere | ShapeType::Capsule | ShapeType::Hull
            ) {
                convex = true;
                break;
            }
        }
        if !convex {
            return Err(validation::invalid(
                "body.closest_point",
                InvalidValueReason::InvalidCombination,
            ));
        }
        let distance = unsafe {
            ffi::b3Body_GetClosestPoint(body_id.into_raw(), &mut point, target.into_raw())
        };
        Ok(BodyClosestPoint {
            point: Vec3::from_raw(point),
            distance,
        })
    }

    /// Tries to ray cast against the body's attached shapes.
    pub fn body_cast_ray(
        &self,
        body_id: BodyId,
        origin: impl Into<Pos>,
        translation: impl Into<Vec3>,
        filter: QueryFilter,
    ) -> Result<Option<BodyCastHit>> {
        let body_transform = self.body_transform(body_id)?;
        self.body_cast_ray_with_transform(body_id, origin, translation, filter, body_transform)
    }

    /// Tries to ray cast against the body using an explicit body transform.
    pub fn body_cast_ray_with_transform(
        &self,
        body_id: BodyId,
        origin: impl Into<Pos>,
        translation: impl Into<Vec3>,
        filter: QueryFilter,
        body_transform: WorldTransform,
    ) -> Result<Option<BodyCastHit>> {
        self.body_cast_ray_with_options(body_id, origin, translation, filter, 1.0, body_transform)
    }

    /// Tries to ray cast against the body with an explicit transform and max fraction.
    pub fn body_cast_ray_with_options(
        &self,
        body_id: BodyId,
        origin: impl Into<Pos>,
        translation: impl Into<Vec3>,
        filter: QueryFilter,
        max_fraction: f32,
        body_transform: WorldTransform,
    ) -> Result<Option<BodyCastHit>> {
        callback_state::check_not_in_callback()?;
        let origin = origin.into().validate()?;
        let translation = translation.into().validate()?;
        validation::ray_max_fraction("body.cast_ray.max_fraction", max_fraction)?;
        let (translation, max_fraction, scale) = normalize_ray(translation, max_fraction)?;
        validate_local_ray(body_transform, origin, translation)?;
        let _call = self.enter_body_call(body_id)?;
        let mut raw = unsafe {
            ffi::b3Body_CastRay(
                body_id.into_raw(),
                origin.into_raw(),
                translation.into_raw(),
                filter.raw(),
                max_fraction,
                body_transform.into_raw(),
            )
        };
        if raw.hit {
            raw.fraction = restore_ray_fraction(raw.fraction, scale)?;
            let shape_id = self.state().storage.resolve_shape(raw.shapeId)?;
            Ok(BodyCastHit::from_raw(raw, shape_id))
        } else {
            Ok(None)
        }
    }

    /// Tries to sweep a shape proxy against the body's attached shapes.
    pub fn body_cast_shape(
        &self,
        body_id: BodyId,
        origin: impl Into<Pos>,
        input: ShapeCastInput,
        filter: QueryFilter,
    ) -> Result<Option<BodyCastHit>> {
        let body_transform = self.body_transform(body_id)?;
        self.body_cast_shape_with_transform(body_id, origin, input, filter, body_transform)
    }

    /// Tries to sweep a shape proxy against the body using an explicit body transform.
    pub fn body_cast_shape_with_transform(
        &self,
        body_id: BodyId,
        origin: impl Into<Pos>,
        input: ShapeCastInput,
        filter: QueryFilter,
        body_transform: WorldTransform,
    ) -> Result<Option<BodyCastHit>> {
        callback_state::check_not_in_callback()?;
        let origin = origin.into().validate()?;
        let (input, scale) = unit_shape_cast(input)?;
        let relative = relative_query_transform(body_transform, origin)?;
        let translation = local_translation(relative.q, input.translation)?;
        let fraction = input.max_fraction;
        let sweep = Vec3::new(
            fraction * translation.x,
            fraction * translation.y,
            fraction * translation.z,
        );
        for &point in input.proxy.points() {
            let local = relative.inverse_point(point);
            validation::vec3("body.cast_shape.local_point", local)?;
            validation::vec3(
                "body.cast_shape.end",
                Vec3::new(local.x + sweep.x, local.y + sweep.y, local.z + sweep.z),
            )?;
        }
        // A mesh shape cast stops a contact tolerance short of the triangle.
        // Cast a point as a ray in the same relative frame so a large world
        // origin cannot round away the point's offset before intersection.
        if let [point] = input.proxy.points()
            && input.proxy.radius() == 0.
            && !input.can_encroach
        {
            let mut hit = self.body_cast_ray_with_options(
                body_id,
                *point,
                input.translation,
                filter,
                input.max_fraction,
                WorldTransform::new(relative.p.into(), relative.q),
            )?;
            if let Some(hit) = &mut hit {
                hit.point = offset_position(origin, hit.point).validate()?;
                hit.fraction = restore_ray_fraction(hit.fraction, scale)?;
            }
            return Ok(hit);
        }
        let raw_input = input.raw();
        let _call = self.enter_body_call(body_id)?;
        let mut raw = unsafe {
            ffi::b3Body_CastShape(
                body_id.into_raw(),
                origin.into_raw(),
                &raw_input.proxy,
                raw_input.translation,
                filter.raw(),
                raw_input.maxFraction,
                raw_input.canEncroach,
                body_transform.into_raw(),
            )
        };
        if raw.hit {
            raw.fraction = restore_ray_fraction(raw.fraction, scale)?;
            let shape_id = self.state().storage.resolve_shape(raw.shapeId)?;
            Ok(BodyCastHit::from_raw(raw, shape_id))
        } else {
            Ok(None)
        }
    }

    /// Tries to test whether a shape proxy overlaps the body.
    pub fn body_overlap_shape(
        &self,
        body_id: BodyId,
        origin: impl Into<Pos>,
        proxy: &ShapeProxy,
        filter: QueryFilter,
    ) -> Result<bool> {
        let body_transform = self.body_transform(body_id)?;
        self.body_overlap_shape_with_transform(body_id, origin, proxy, filter, body_transform)
    }

    /// Tries to test shape overlap against the body using an explicit body transform.
    pub fn body_overlap_shape_with_transform(
        &self,
        body_id: BodyId,
        origin: impl Into<Pos>,
        proxy: &ShapeProxy,
        filter: QueryFilter,
        body_transform: WorldTransform,
    ) -> Result<bool> {
        callback_state::check_not_in_callback()?;
        let origin = origin.into().validate()?;
        relative_query_transform(body_transform, origin)?;
        let raw_proxy = proxy.raw();
        let _call = self.enter_body_call(body_id)?;
        Ok(unsafe {
            ffi::b3Body_OverlapShape(
                body_id.into_raw(),
                origin.into_raw(),
                &raw_proxy,
                filter.raw(),
                body_transform.into_raw(),
            )
        })
    }

    /// Tries to collect mover collision planes against the body.
    pub fn body_collide_mover(
        &self,
        body_id: BodyId,
        origin: impl Into<Pos>,
        mover: &Capsule,
        filter: QueryFilter,
    ) -> Result<Vec<MoverPlane>> {
        let body_transform = self.body_transform(body_id)?;
        self.body_collide_mover_with_transform(body_id, origin, mover, filter, body_transform)
    }

    /// Tries to collect mover collision planes using an explicit body transform.
    pub fn body_collide_mover_with_transform(
        &self,
        body_id: BodyId,
        origin: impl Into<Pos>,
        mover: &Capsule,
        filter: QueryFilter,
        body_transform: WorldTransform,
    ) -> Result<Vec<MoverPlane>> {
        let mut out = Vec::new();
        self.body_collide_mover_into_with_transform(
            body_id,
            origin,
            mover,
            filter,
            body_transform,
            &mut out,
        )?;
        Ok(out)
    }

    /// Tries to write mover collision planes into `out`.
    pub fn body_collide_mover_into_with_transform(
        &self,
        body_id: BodyId,
        origin: impl Into<Pos>,
        mover: &Capsule,
        filter: QueryFilter,
        body_transform: WorldTransform,
        out: &mut Vec<MoverPlane>,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let origin = origin.into().validate()?;
        mover.validate()?;
        relative_query_transform(body_transform, origin)?;

        let _call = self.enter_body_call(body_id)?;
        let count = unsafe { ffi::b3Body_GetShapeCount(body_id.into_raw()) }.max(0) as usize;
        let limit = MAX_BODY_MOVER_PLANE_CAPACITY.max(count);
        let mut capacity = INITIAL_BODY_MOVER_PLANE_CAPACITY;
        let mut raw_planes = self
            .state()
            .query_scratch
            .planes
            .try_borrow_mut()
            .map_err(|_| Error::NativeFailure)?;
        loop {
            raw_planes.clear();
            raw_planes
                .try_reserve(capacity)
                .map_err(|_| Error::AllocationFailed)?;
            let raw_count = unsafe {
                ffi::b3Body_CollideMover(
                    body_id.into_raw(),
                    raw_planes.as_mut_ptr(),
                    capacity as i32,
                    origin.into_raw(),
                    mover.raw(),
                    filter.raw(),
                    body_transform.into_raw(),
                )
            };
            let filled = raw_count.clamp(0, capacity as i32) as usize;
            unsafe { raw_planes.set_len(filled) };

            if raw_count < capacity as i32 || capacity == limit {
                return ffi_vec::map_into_transactional(out, raw_planes.drain(..), |raw| {
                    self.state()
                        .storage
                        .resolve_shape(raw.shapeId)
                        .map(|shape_id| MoverPlane::from_raw(shape_id, raw.result))
                });
            }

            capacity = (capacity * 2).min(limit);
        }
    }

    /// Tries to collect shape ids attached to the body.
    pub fn body_shapes(&self, body_id: BodyId) -> Result<Vec<ShapeId>> {
        let mut out = Vec::new();
        self.body_shapes_into(body_id, &mut out)?;
        Ok(out)
    }

    /// Tries to write shape ids attached to the body into `out`.
    pub fn body_shapes_into(&self, body_id: BodyId, out: &mut Vec<ShapeId>) -> Result<()> {
        let _call = self.enter_body_call(body_id)?;
        let capacity = unsafe { ffi::b3Body_GetShapeCount(body_id.into_raw()) }.max(0) as usize;
        let mut raw = self
            .state()
            .query_scratch
            .shapes
            .try_borrow_mut()
            .map_err(|_| Error::NativeFailure)?;
        unsafe {
            ffi_vec::fill_from_ffi(&mut raw, capacity, |ptr: *mut ffi::b3ShapeId, cap| {
                ffi::b3Body_GetShapes(body_id.into_raw(), ptr.cast(), cap)
            })
        };
        ffi_vec::map_into_transactional(out, raw.drain(..), |raw| {
            self.state().storage.resolve_shape(raw)
        })
    }

    /// Tries to collect joint ids attached to the body.
    pub fn body_joints(&self, body_id: BodyId) -> Result<Vec<JointId>> {
        let mut out = Vec::new();
        self.body_joints_into(body_id, &mut out)?;
        Ok(out)
    }

    /// Tries to write joint ids attached to the body into `out`.
    pub fn body_joints_into(&self, body_id: BodyId, out: &mut Vec<JointId>) -> Result<()> {
        let _call = self.enter_body_call(body_id)?;
        let capacity = unsafe { ffi::b3Body_GetJointCount(body_id.into_raw()) }.max(0) as usize;
        let mut raw = self
            .state()
            .query_scratch
            .joints
            .try_borrow_mut()
            .map_err(|_| Error::NativeFailure)?;
        unsafe {
            ffi_vec::fill_from_ffi(&mut raw, capacity, |ptr: *mut ffi::b3JointId, cap| {
                ffi::b3Body_GetJoints(body_id.into_raw(), ptr.cast(), cap)
            })
        };
        ffi_vec::map_into_transactional(out, raw.drain(..), |raw| {
            self.state().storage.resolve_joint(raw)
        })
    }

    /// Tries to collect current contact data for the body.
    pub fn body_contacts(&self, body_id: BodyId) -> Result<Vec<ContactData>> {
        let mut out = Vec::new();
        self.body_contacts_into(body_id, &mut out)?;
        Ok(out)
    }

    /// Tries to write current contact data for the body into `out`.
    pub fn body_contacts_into(&self, body_id: BodyId, out: &mut Vec<ContactData>) -> Result<()> {
        let _call = self.enter_body_call(body_id)?;
        let capacity =
            unsafe { ffi::b3Body_GetContactCapacity(body_id.into_raw()) }.max(0) as usize;
        let mut raw = self
            .state()
            .query_scratch
            .contacts
            .try_borrow_mut()
            .map_err(|_| Error::NativeFailure)?;
        unsafe {
            ffi_vec::fill_from_ffi(&mut raw, capacity, |ptr, cap| {
                ffi::b3Body_GetContactData(body_id.into_raw(), ptr, cap)
            })
        };
        ffi_vec::map_into_transactional(out, raw.drain(..), |raw| {
            let contact_id = self.state().storage.resolve_contact(raw.contactId)?;
            let shape_id_a = self.state().storage.resolve_shape(raw.shapeIdA)?;
            let shape_id_b = self.state().storage.resolve_shape(raw.shapeIdB)?;
            Ok(unsafe { ContactData::from_raw_parts(raw, contact_id, shape_id_a, shape_id_b) })
        })
    }
}

fn offset_position(p: Pos, offset: Pos) -> Pos {
    Pos::new(p.x + offset.x, p.y + offset.y, p.z + offset.z)
}

fn validate_world_center_budget(
    transform: WorldTransform,
    local: Vec3,
    context: &'static str,
) -> Result<Pos> {
    validation::rotatable_vec3(context, local)?;
    let out_of_range = |_| validation::invalid(context, InvalidValueReason::OutOfRange);
    // Match b3TransformWorldPoint: rotate in f32, then add in world precision.
    let q = transform.q;
    let inner = vec3_cross(q.v, local).plus(local.scaled(q.s));
    let rotated = local.plus(vec3_cross(q.v, inner).scaled(2.));
    validation::vec3(context, rotated).map_err(out_of_range)?;
    let center = offset_position(transform.p, rotated.into());
    validation::position(context, center).map_err(out_of_range)?;

    // The solver reconstructs the origin as center - R * local after each turn.
    let reach = local.x.abs() + local.y.abs() + local.z.abs();
    for extent in [reach, -reach] {
        let origin = offset_position(center, [extent; 3].into());
        validation::position(context, origin).map_err(out_of_range)?;
    }
    Ok(center)
}

fn center_displacement(
    body: ffi::b3BodyId,
    transform: WorldTransform,
    local: Vec3,
    context: &'static str,
) -> Result<Vec3> {
    let center = validate_world_center_budget(transform, local, context)?;
    let old = Pos::from_raw(unsafe { ffi::b3Body_GetWorldCenter(body) });
    validation::relative_position(context, center, old)
        .map_err(|_| validation::invalid(context, InvalidValueReason::OutOfRange))
}

fn validate_target_velocities(
    body: ffi::b3BodyId,
    target: WorldTransform,
    time_step: f32,
) -> Result<()> {
    const CONTEXT: &str = "body.target_transform";
    let invalid = || validation::invalid(CONTEXT, InvalidValueReason::OutOfRange);
    let inv_dt = time_step.recip();
    if !inv_dt.is_finite() {
        return Err(invalid());
    }
    let local = Vec3::from_raw(unsafe { ffi::b3Body_GetLocalCenter(body) });
    let linear = center_displacement(body, target, local, CONTEXT)?.scaled(inv_dt);
    if !vec3_dot(linear, linear).is_finite() {
        return Err(invalid());
    }

    // b3Body_SetTargetTransform takes the shortest arc, then multiplies
    // (q2 - q1) by conjugate(q1) before scaling the vector part.
    let q1 = Quat::from_raw(unsafe { ffi::b3Body_GetRotation(body) });
    let mut q2 = target.q;
    if vec3_dot(q1.v, q2.v) + q1.s * q2.s < 0. {
        q2 = Quat::new(q2.v.scaled(-1.), -q2.s);
    }
    let dv = q2.v.minus(q1.v);
    let conjugate = q1.v.scaled(-1.);
    let omega = vec3_cross(dv, conjugate)
        .plus(conjugate.scaled(q2.s - q1.s))
        .plus(dv.scaled(q1.s));
    if !omega.scaled(2. * inv_dt).is_valid() {
        return Err(invalid());
    }
    Ok(())
}

pub(super) fn validate_mass_center_velocity_shift(
    body: ffi::b3BodyId,
    new_local_center: Vec3,
) -> Result<()> {
    const CONTEXT: &str = "body.mass_center";
    let transform = WorldTransform::from_raw(unsafe { ffi::b3Body_GetTransform(body) });
    let delta = center_displacement(body, transform, new_local_center, CONTEXT)?;
    let omega = Vec3::from_raw(unsafe { ffi::b3Body_GetAngularVelocity(body) });
    let velocity = Vec3::from_raw(unsafe { ffi::b3Body_GetLinearVelocity(body) });
    let shift = vec3_cross(omega, delta);
    if !shift.is_valid() || !velocity.plus(shift).is_valid() {
        return Err(validation::invalid(CONTEXT, InvalidValueReason::OutOfRange));
    }
    Ok(())
}

fn receives_load(body: ffi::b3BodyId, wake: bool) -> bool {
    unsafe {
        ffi::b3Body_IsAwake(body)
            || (wake
                && ffi::b3Body_IsEnabled(body)
                && ffi::b3Body_GetType(body) == BodyType::Dynamic.into_raw())
    }
}

fn moment_at_point(body: ffi::b3BodyId, point: Pos, load: Vec3) -> Result<Vec3> {
    let center = Pos::from_raw(unsafe { ffi::b3Body_GetWorldCenter(body) });
    let arm = validation::relative_position("body.lever_arm", point, center)?;
    let moment = vec3_cross(arm, load);
    validation::vec3("body.moment", moment)?;
    Ok(moment)
}

fn multiply_matrix(matrix: Matrix3, vector: Vec3) -> Vec3 {
    matrix
        .cx
        .scaled(vector.x)
        .plus(matrix.cy.scaled(vector.y))
        .plus(matrix.cz.scaled(vector.z))
}

fn inverse_inertia_world(body: ffi::b3BodyId, moment: Vec3) -> Vec3 {
    let inverse = Matrix3::from_raw(unsafe { ffi::b3Body_GetWorldInverseRotationalInertia(body) });
    multiply_matrix(inverse, moment)
}

fn validate_force(body: ffi::b3BodyId, force: Vec3) -> Result<()> {
    let inverse_mass = unsafe { ffi::b3Body_GetInverseMass(body) };
    validation::vec3("body.linear_acceleration", force.scaled(inverse_mass))
}

fn validate_torque(body: ffi::b3BodyId, torque: Vec3) -> Result<()> {
    validation::vec3(
        "body.angular_acceleration",
        inverse_inertia_world(body, torque),
    )
}

fn validate_angular_delta(body: ffi::b3BodyId, delta: Vec3) -> Result<()> {
    validation::vec3("body.angular_velocity_delta", delta)?;
    let velocity = Vec3::from_raw(unsafe { ffi::b3Body_GetAngularVelocity(body) });
    validation::vec3("body.angular_velocity", velocity.plus(delta))
}

fn validate_linear_impulse(
    body: ffi::b3BodyId,
    impulse: Vec3,
    point: Option<Pos>,
    wake: bool,
) -> Result<()> {
    if !receives_load(body, wake) {
        return Ok(());
    }
    let inverse_mass = unsafe { ffi::b3Body_GetInverseMass(body) };
    let velocity = Vec3::from_raw(unsafe { ffi::b3Body_GetLinearVelocity(body) });
    let next = velocity.plus(impulse.scaled(inverse_mass));
    validation::vec3("body.linear_velocity", next)?;
    validation::finite("body.linear_speed_squared", vec3_dot(next, next))?;
    if let Some(point) = point {
        let moment = moment_at_point(body, point, impulse)?;
        validate_angular_delta(body, inverse_inertia_world(body, moment))?;
    }
    Ok(())
}

fn validate_angular_impulse(body: ffi::b3BodyId, impulse: Vec3) -> Result<()> {
    validation::rotatable_vec3("body.angular_impulse", impulse)?;
    if unsafe { ffi::b3Body_IsFixedRotation(body) } {
        return Ok(());
    }
    let inertia = Matrix3::from_raw(unsafe { ffi::b3Body_GetLocalRotationalInertia(body) });
    let cofactor = vec3_cross(inertia.cy, inertia.cz);
    let determinant = vec3_dot(inertia.cx, cofactor);
    if determinant <= 1000.0 * f32::MIN_POSITIVE {
        return Ok(());
    }
    let reciprocal = determinant.recip();
    let inverse = Matrix3 {
        cx: cofactor.scaled(reciprocal),
        cy: vec3_cross(inertia.cz, inertia.cx).scaled(reciprocal),
        cz: vec3_cross(inertia.cx, inertia.cy).scaled(reciprocal),
    };
    let local = Vec3::from_raw(unsafe { ffi::b3Body_GetLocalVector(body, impulse.into_raw()) });
    let delta =
        validation::rotatable_vec3("body.local_angular_delta", multiply_matrix(inverse, local))?;
    let world_delta = Vec3::from_raw(unsafe { ffi::b3Body_GetWorldVector(body, delta.into_raw()) });
    validate_angular_delta(body, world_delta)
}

#[inline]
fn relative_query_transform(transform: WorldTransform, origin: Pos) -> Result<Transform> {
    validation::position("body.query_transform.position", transform.p)?;
    validation::quaternion("body.query_transform.rotation", transform.q)?;
    let delta = validation::relative_position(
        "body.query_transform.relative_position",
        transform.p,
        origin,
    )?;
    Ok(Transform::new(delta, transform.q))
}

fn local_translation(rotation: Quat, translation: Vec3) -> Result<Vec3> {
    validation::rotatable_vec3("body.query_transform.translation", translation)?;
    let local = Transform::new(Vec3::ZERO, rotation).inverse_point(translation);
    validation::vec3("body.query_transform.local_translation", local)?;
    Ok(local)
}

pub(super) fn validate_local_ray(
    transform: WorldTransform,
    origin: Pos,
    translation: Vec3,
) -> Result<()> {
    let relative = relative_query_transform(transform, origin)?;
    validation::vec3("ray_cast.local_origin", relative.inverse_point(Vec3::ZERO))?;
    local_translation(relative.q, translation)?;
    Ok(())
}
