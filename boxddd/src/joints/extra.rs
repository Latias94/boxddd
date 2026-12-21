use super::*;

/// Cartesian axis for a linear motion lock.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Axis {
    /// The X axis.
    X,
    /// The Y axis.
    Y,
    /// The Z axis.
    Z,
}
impl World {
    /// Returns whether the joint is awake.
    pub fn joint_is_awake(&self, joint_id: JointId) -> Result<bool> {
        let _call = self.enter_joint_call(joint_id)?;
        Ok(unsafe { ffi::b3Joint_IsAwake(joint_id.into_raw()) })
    }

    /// Locks or unlocks translation along one axis.
    pub fn enable_motion_lock_joint_linear_lock(
        &mut self,
        joint_id: JointId,
        axis: Axis,
        enabled: bool,
    ) -> Result<()> {
        family_method!(self, joint_id, JointType::MotionLock, {
            unsafe {
                ffi::b3MotionLockJoint_EnableLinearLock(joint_id.into_raw(), axis as i32, enabled)
            }
        })
    }

    /// Returns whether translation is locked along the axis.
    pub fn motion_lock_joint_linear_lock_enabled(
        &self,
        joint_id: JointId,
        axis: Axis,
    ) -> Result<bool> {
        family_method!(self, joint_id, JointType::MotionLock, {
            unsafe { ffi::b3MotionLockJoint_IsLinearLockEnabled(joint_id.into_raw(), axis as i32) }
        })
    }

    /// Sets the contact point local to body A and the unit contact normal.
    pub fn set_tire_joint_contact(
        &mut self,
        joint_id: JointId,
        local_point_a: impl Into<Vec3>,
        normal: impl Into<Vec3>,
    ) -> Result<()> {
        family_method!(self, joint_id, JointType::Tire, {
            let local_point_a = local_point_a.into();
            let normal = normal.into();
            validation::vec3("tire_joint.local_point_a", local_point_a)?;
            validation::unit_vector("tire_joint.normal", normal)?;
            unsafe {
                ffi::b3TireJoint_SetContact(
                    joint_id.into_raw(),
                    local_point_a.into_raw(),
                    normal.into_raw(),
                )
            }
        })
    }

    /// Locks or unlocks rotation about joint frame A's X and Y axes. Z rotation stays free.
    pub fn enable_motion_lock_joint_angular_lock(
        &mut self,
        joint_id: JointId,
        value: bool,
    ) -> Result<()> {
        family_method!(self, joint_id, JointType::MotionLock, {
            unsafe { ffi::b3MotionLockJoint_EnableAngularLock(joint_id.into_raw(), value) }
        })
    }

    /// Returns whether rotation about joint frame A's X and Y axes is locked. Z remains free.
    pub fn motion_lock_joint_angular_lock_enabled(&self, joint_id: JointId) -> Result<bool> {
        family_method!(self, joint_id, JointType::MotionLock, {
            unsafe { ffi::b3MotionLockJoint_IsAngularLockEnabled(joint_id.into_raw()) }
        })
    }

    /// Sets the target linear velocity.
    pub fn set_mover_joint_linear_velocity(
        &mut self,
        joint_id: JointId,
        value: impl Into<Vec3>,
    ) -> Result<()> {
        family_method!(self, joint_id, JointType::Mover, {
            let value = value.into();
            validation::vec3("mover_joint.linear_velocity", value)?;
            unsafe { ffi::b3MoverJoint_SetLinearVelocity(joint_id.into_raw(), value.into_raw()) }
        })
    }

    /// Returns the target linear velocity.
    pub fn mover_joint_linear_velocity(&self, joint_id: JointId) -> Result<Vec3> {
        family_method!(self, joint_id, JointType::Mover, {
            Vec3::from_raw(unsafe { ffi::b3MoverJoint_GetLinearVelocity(joint_id.into_raw()) })
        })
    }

    /// Limits the force used to reach the target velocity.
    pub fn set_mover_joint_max_velocity_force(
        &mut self,
        joint_id: JointId,
        value: f32,
    ) -> Result<()> {
        family_method!(self, joint_id, JointType::Mover, {
            validation::nonnegative("mover_joint.max_velocity_force", value)?;
            unsafe { ffi::b3MoverJoint_SetMaxVelocityForce(joint_id.into_raw(), value) }
        })
    }

    /// Returns the velocity force limit.
    pub fn mover_joint_max_velocity_force(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Mover, {
            unsafe { ffi::b3MoverJoint_GetMaxVelocityForce(joint_id.into_raw()) }
        })
    }

    /// Sets the spring rest length.
    pub fn set_pogo_joint_rest_length(&mut self, joint_id: JointId, value: f32) -> Result<()> {
        family_method!(self, joint_id, JointType::Pogo, {
            validation::nonnegative("pogo_joint.rest_length", value)?;
            unsafe { ffi::b3PogoJoint_SetRestLength(joint_id.into_raw(), value) }
        })
    }

    /// Returns the spring rest length.
    pub fn pogo_joint_rest_length(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Pogo, {
            unsafe { ffi::b3PogoJoint_GetRestLength(joint_id.into_raw()) }
        })
    }

    /// Sets the spring frequency in hertz.
    pub fn set_pogo_joint_spring_hertz(&mut self, joint_id: JointId, value: f32) -> Result<()> {
        family_method!(self, joint_id, JointType::Pogo, {
            validation::nonnegative("pogo_joint.spring_hertz", value)?;
            unsafe { ffi::b3PogoJoint_SetSpringHertz(joint_id.into_raw(), value) }
        })
    }

    /// Returns the spring frequency in hertz.
    pub fn pogo_joint_spring_hertz(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Pogo, {
            unsafe { ffi::b3PogoJoint_GetSpringHertz(joint_id.into_raw()) }
        })
    }

    /// Sets the dimensionless spring damping ratio.
    pub fn set_pogo_joint_spring_damping_ratio(
        &mut self,
        joint_id: JointId,
        value: f32,
    ) -> Result<()> {
        family_method!(self, joint_id, JointType::Pogo, {
            validation::nonnegative("pogo_joint.spring_damping_ratio", value)?;
            unsafe { ffi::b3PogoJoint_SetSpringDampingRatio(joint_id.into_raw(), value) }
        })
    }

    /// Returns the spring damping ratio.
    pub fn pogo_joint_spring_damping_ratio(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Pogo, {
            unsafe { ffi::b3PogoJoint_GetSpringDampingRatio(joint_id.into_raw()) }
        })
    }

    /// Limits the spring tension force.
    pub fn set_pogo_joint_max_tension_force(
        &mut self,
        joint_id: JointId,
        value: f32,
    ) -> Result<()> {
        family_method!(self, joint_id, JointType::Pogo, {
            validation::nonnegative("pogo_joint.max_tension_force", value)?;
            unsafe { ffi::b3PogoJoint_SetMaxTensionForce(joint_id.into_raw(), value) }
        })
    }

    /// Returns the tension force limit.
    pub fn pogo_joint_max_tension_force(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Pogo, {
            unsafe { ffi::b3PogoJoint_GetMaxTensionForce(joint_id.into_raw()) }
        })
    }

    /// Limits the spring compression force.
    pub fn set_pogo_joint_max_compression_force(
        &mut self,
        joint_id: JointId,
        value: f32,
    ) -> Result<()> {
        family_method!(self, joint_id, JointType::Pogo, {
            validation::nonnegative("pogo_joint.max_compression_force", value)?;
            unsafe { ffi::b3PogoJoint_SetMaxCompressionForce(joint_id.into_raw(), value) }
        })
    }

    /// Returns the compression force limit.
    pub fn pogo_joint_max_compression_force(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Pogo, {
            unsafe { ffi::b3PogoJoint_GetMaxCompressionForce(joint_id.into_raw()) }
        })
    }

    /// Sets the unit suspension normal.
    pub fn set_pogo_joint_normal(
        &mut self,
        joint_id: JointId,
        value: impl Into<Vec3>,
    ) -> Result<()> {
        family_method!(self, joint_id, JointType::Pogo, {
            let value = value.into();
            validation::unit_vector("pogo_joint.normal", value)?;
            unsafe { ffi::b3PogoJoint_SetNormal(joint_id.into_raw(), value.into_raw()) }
        })
    }

    /// Returns the suspension normal.
    pub fn pogo_joint_normal(&self, joint_id: JointId) -> Result<Vec3> {
        family_method!(self, joint_id, JointType::Pogo, {
            Vec3::from_raw(unsafe { ffi::b3PogoJoint_GetNormal(joint_id.into_raw()) })
        })
    }

    /// Returns the current suspension length.
    pub fn pogo_joint_current_length(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Pogo, {
            unsafe { ffi::b3PogoJoint_GetCurrentLength(joint_id.into_raw()) }
        })
    }

    /// Returns the current suspension speed.
    pub fn pogo_joint_current_speed(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Pogo, {
            unsafe { ffi::b3PogoJoint_GetCurrentSpeed(joint_id.into_raw()) }
        })
    }

    /// Returns the last suspension impulse.
    pub fn pogo_joint_impulse(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Pogo, {
            unsafe { ffi::b3PogoJoint_GetImpulse(joint_id.into_raw()) }
        })
    }

    /// Returns the tire contact normal.
    pub fn tire_joint_normal(&self, joint_id: JointId) -> Result<Vec3> {
        family_method!(self, joint_id, JointType::Tire, {
            Vec3::from_raw(unsafe { ffi::b3TireJoint_GetNormal(joint_id.into_raw()) })
        })
    }

    /// Sets the tire braking force.
    pub fn set_tire_joint_brake_force(&mut self, joint_id: JointId, value: f32) -> Result<()> {
        family_method!(self, joint_id, JointType::Tire, {
            validation::nonnegative("tire_joint.brake_force", value)?;
            unsafe { ffi::b3TireJoint_SetBrakeForce(joint_id.into_raw(), value) }
        })
    }

    /// Returns the braking force.
    pub fn tire_joint_brake_force(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_GetBrakeForce(joint_id.into_raw()) }
        })
    }

    /// Returns the tire suspension length.
    pub fn tire_joint_suspension_length(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_GetSuspensionLength(joint_id.into_raw()) }
        })
    }

    /// Returns the normal contact force.
    pub fn tire_joint_normal_force(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_GetNormalForce(joint_id.into_raw()) }
        })
    }

    /// Returns the lateral tire force.
    pub fn tire_joint_lateral_force(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_GetLateralForce(joint_id.into_raw()) }
        })
    }

    /// Returns the rolling force.
    pub fn tire_joint_rolling_force(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_GetRollingForce(joint_id.into_raw()) }
        })
    }

    /// Returns whether the tire force is saturated.
    pub fn tire_joint_saturated(&self, joint_id: JointId) -> Result<bool> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_IsSaturated(joint_id.into_raw()) }
        })
    }

    /// Returns the suspension impulse.
    pub fn tire_joint_suspension_impulse(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_GetSuspensionImpulse(joint_id.into_raw()) }
        })
    }

    /// Returns the suspension stop impulse.
    pub fn tire_joint_stop_impulse(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_GetStopImpulse(joint_id.into_raw()) }
        })
    }

    /// Returns the lateral tire impulse.
    pub fn tire_joint_lateral_impulse(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_GetLateralImpulse(joint_id.into_raw()) }
        })
    }

    /// Returns the rolling impulse.
    pub fn tire_joint_rolling_impulse(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_GetRollingImpulse(joint_id.into_raw()) }
        })
    }
}
