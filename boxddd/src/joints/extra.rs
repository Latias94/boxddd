use super::*;
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}
impl World {
    pub fn joint_is_awake(&self, joint_id: JointId) -> Result<bool> {
        let _call = self.enter_joint_call(joint_id)?;
        Ok(unsafe { ffi::b3Joint_IsAwake(joint_id.into_raw()) })
    }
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
    pub fn motion_lock_joint_linear_lock_enabled(
        &self,
        joint_id: JointId,
        axis: Axis,
    ) -> Result<bool> {
        family_method!(self, joint_id, JointType::MotionLock, {
            unsafe { ffi::b3MotionLockJoint_IsLinearLockEnabled(joint_id.into_raw(), axis as i32) }
        })
    }
    pub fn set_tire_joint_contact(
        &mut self,
        joint_id: JointId,
        local_point_a: Vec3,
        normal: Vec3,
    ) -> Result<()> {
        family_method!(self, joint_id, JointType::Tire, {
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
    pub fn enable_motion_lock_joint_angular_lock(
        &mut self,
        joint_id: JointId,
        value: bool,
    ) -> Result<()> {
        family_method!(self, joint_id, JointType::MotionLock, {
            unsafe { ffi::b3MotionLockJoint_EnableAngularLock(joint_id.into_raw(), value) }
        })
    }
    pub fn motion_lock_joint_angular_lock_enabled(&self, joint_id: JointId) -> Result<bool> {
        family_method!(self, joint_id, JointType::MotionLock, {
            unsafe { ffi::b3MotionLockJoint_IsAngularLockEnabled(joint_id.into_raw()) }
        })
    }
    pub fn set_mover_joint_linear_velocity(
        &mut self,
        joint_id: JointId,
        value: Vec3,
    ) -> Result<()> {
        family_method!(self, joint_id, JointType::Mover, {
            validation::vec3("mover_joint_linear_velocity", value)?;
            unsafe { ffi::b3MoverJoint_SetLinearVelocity(joint_id.into_raw(), value.into_raw()) }
        })
    }
    pub fn mover_joint_linear_velocity(&self, joint_id: JointId) -> Result<Vec3> {
        family_method!(self, joint_id, JointType::Mover, {
            Vec3::from_raw(unsafe { ffi::b3MoverJoint_GetLinearVelocity(joint_id.into_raw()) })
        })
    }
    pub fn set_mover_joint_max_velocity_force(
        &mut self,
        joint_id: JointId,
        value: f32,
    ) -> Result<()> {
        family_method!(self, joint_id, JointType::Mover, {
            validation::nonnegative("mover_joint_max_velocity_force", value)?;
            unsafe { ffi::b3MoverJoint_SetMaxVelocityForce(joint_id.into_raw(), value) }
        })
    }
    pub fn mover_joint_max_velocity_force(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Mover, {
            unsafe { ffi::b3MoverJoint_GetMaxVelocityForce(joint_id.into_raw()) }
        })
    }
    pub fn set_pogo_joint_rest_length(&mut self, joint_id: JointId, value: f32) -> Result<()> {
        family_method!(self, joint_id, JointType::Pogo, {
            validation::nonnegative("pogo_joint_rest_length", value)?;
            unsafe { ffi::b3PogoJoint_SetRestLength(joint_id.into_raw(), value) }
        })
    }
    pub fn pogo_joint_rest_length(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Pogo, {
            unsafe { ffi::b3PogoJoint_GetRestLength(joint_id.into_raw()) }
        })
    }
    pub fn set_pogo_joint_spring_hertz(&mut self, joint_id: JointId, value: f32) -> Result<()> {
        family_method!(self, joint_id, JointType::Pogo, {
            validation::nonnegative("pogo_joint_spring_hertz", value)?;
            unsafe { ffi::b3PogoJoint_SetSpringHertz(joint_id.into_raw(), value) }
        })
    }
    pub fn pogo_joint_spring_hertz(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Pogo, {
            unsafe { ffi::b3PogoJoint_GetSpringHertz(joint_id.into_raw()) }
        })
    }
    pub fn set_pogo_joint_spring_damping_ratio(
        &mut self,
        joint_id: JointId,
        value: f32,
    ) -> Result<()> {
        family_method!(self, joint_id, JointType::Pogo, {
            validation::nonnegative("pogo_joint_spring_damping_ratio", value)?;
            unsafe { ffi::b3PogoJoint_SetSpringDampingRatio(joint_id.into_raw(), value) }
        })
    }
    pub fn pogo_joint_spring_damping_ratio(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Pogo, {
            unsafe { ffi::b3PogoJoint_GetSpringDampingRatio(joint_id.into_raw()) }
        })
    }
    pub fn set_pogo_joint_max_tension_force(
        &mut self,
        joint_id: JointId,
        value: f32,
    ) -> Result<()> {
        family_method!(self, joint_id, JointType::Pogo, {
            validation::nonnegative("pogo_joint_max_tension_force", value)?;
            unsafe { ffi::b3PogoJoint_SetMaxTensionForce(joint_id.into_raw(), value) }
        })
    }
    pub fn pogo_joint_max_tension_force(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Pogo, {
            unsafe { ffi::b3PogoJoint_GetMaxTensionForce(joint_id.into_raw()) }
        })
    }
    pub fn set_pogo_joint_max_compression_force(
        &mut self,
        joint_id: JointId,
        value: f32,
    ) -> Result<()> {
        family_method!(self, joint_id, JointType::Pogo, {
            validation::nonnegative("pogo_joint_max_compression_force", value)?;
            unsafe { ffi::b3PogoJoint_SetMaxCompressionForce(joint_id.into_raw(), value) }
        })
    }
    pub fn pogo_joint_max_compression_force(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Pogo, {
            unsafe { ffi::b3PogoJoint_GetMaxCompressionForce(joint_id.into_raw()) }
        })
    }
    pub fn set_pogo_joint_normal(&mut self, joint_id: JointId, value: Vec3) -> Result<()> {
        family_method!(self, joint_id, JointType::Pogo, {
            validation::unit_vector("pogo_joint_normal", value)?;
            unsafe { ffi::b3PogoJoint_SetNormal(joint_id.into_raw(), value.into_raw()) }
        })
    }
    pub fn pogo_joint_normal(&self, joint_id: JointId) -> Result<Vec3> {
        family_method!(self, joint_id, JointType::Pogo, {
            Vec3::from_raw(unsafe { ffi::b3PogoJoint_GetNormal(joint_id.into_raw()) })
        })
    }
    pub fn pogo_joint_current_length(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Pogo, {
            unsafe { ffi::b3PogoJoint_GetCurrentLength(joint_id.into_raw()) }
        })
    }
    pub fn pogo_joint_current_speed(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Pogo, {
            unsafe { ffi::b3PogoJoint_GetCurrentSpeed(joint_id.into_raw()) }
        })
    }
    pub fn pogo_joint_impulse(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Pogo, {
            unsafe { ffi::b3PogoJoint_GetImpulse(joint_id.into_raw()) }
        })
    }
    pub fn tire_joint_normal(&self, joint_id: JointId) -> Result<Vec3> {
        family_method!(self, joint_id, JointType::Tire, {
            Vec3::from_raw(unsafe { ffi::b3TireJoint_GetNormal(joint_id.into_raw()) })
        })
    }
    pub fn set_tire_joint_brake_force(&mut self, joint_id: JointId, value: f32) -> Result<()> {
        family_method!(self, joint_id, JointType::Tire, {
            validation::nonnegative("tire_joint_brake_force", value)?;
            unsafe { ffi::b3TireJoint_SetBrakeForce(joint_id.into_raw(), value) }
        })
    }
    pub fn tire_joint_brake_force(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_GetBrakeForce(joint_id.into_raw()) }
        })
    }
    pub fn tire_joint_suspension_length(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_GetSuspensionLength(joint_id.into_raw()) }
        })
    }
    pub fn tire_joint_normal_force(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_GetNormalForce(joint_id.into_raw()) }
        })
    }
    pub fn tire_joint_lateral_force(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_GetLateralForce(joint_id.into_raw()) }
        })
    }
    pub fn tire_joint_rolling_force(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_GetRollingForce(joint_id.into_raw()) }
        })
    }
    pub fn tire_joint_saturated(&self, joint_id: JointId) -> Result<bool> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_IsSaturated(joint_id.into_raw()) }
        })
    }
    pub fn tire_joint_suspension_impulse(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_GetSuspensionImpulse(joint_id.into_raw()) }
        })
    }
    pub fn tire_joint_stop_impulse(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_GetStopImpulse(joint_id.into_raw()) }
        })
    }
    pub fn tire_joint_lateral_impulse(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_GetLateralImpulse(joint_id.into_raw()) }
        })
    }
    pub fn tire_joint_rolling_impulse(&self, joint_id: JointId) -> Result<f32> {
        family_method!(self, joint_id, JointType::Tire, {
            unsafe { ffi::b3TireJoint_GetRollingImpulse(joint_id.into_raw()) }
        })
    }
}
