use super::*;
use crate::error::InvalidValueReason;

impl World {
    /// Tries to simulate one fixed time step.
    ///
    /// This runs collision detection, integration, and constraint solving. The
    /// `time_step` should normally be fixed, and `sub_step_count` controls solver
    /// accuracy and must be in `1..=1024`. An outer error means Box3D did not
    /// step. After advancement, inspect the outcome or use
    /// `world.step(dt, 4)?.into_result()?` to
    /// propagate failures reported by callbacks.
    ///
    /// After creating shapes with `update_body_mass = false`, call
    /// [`Self::apply_mass_from_shapes`] or [`Self::set_body_mass_data`] before
    /// stepping with the body enabled.
    #[inline]
    pub fn step(&mut self, time_step: f32, sub_step_count: i32) -> Result<StepOutcome> {
        self.drive_step(time_step, sub_step_count, |world, _| unsafe {
            ffi::b3World_Step(world, time_step, sub_step_count)
        })
    }

    /// Checks step inputs, world health, deferred mass and recording capacity
    /// without applying forces, advancing time or consuming events.
    pub fn check_step_ready(&self, time_step: f32, sub_step_count: i32) -> Result<()> {
        callback_state::check_not_in_callback()?;
        validation::nonnegative("world.step.time_step", time_step)?;
        // Leave headroom for multiple solver stages per sub-step in Box3D's
        // 16-bit synchronization indices.
        if !(1..=1024).contains(&sub_step_count) {
            return Err(validation::invalid(
                "world.step.sub_step_count",
                InvalidValueReason::OutOfRange,
            ));
        }
        let _call = self.enter_world_call()?;
        if time_step > 0.0 {
            let max_linear_speed = unsafe { ffi::b3World_GetMaximumLinearSpeed(self.raw()) };
            // Match the solver's f32 time scales and reserve room for swept bounds.
            let sub_steps = sub_step_count as f32;
            let inv_dt = 1.0_f32 / time_step;
            let h = time_step / sub_steps;
            let inv_h = sub_steps * inv_dt;
            let max_step_displacement = time_step * max_linear_speed;
            if !(h > 0.0
                && h.is_finite()
                && time_step <= f32::MAX / 16.0
                && inv_dt.is_finite()
                && inv_h.is_finite()
                && (std::f32::consts::TAU * inv_h).is_finite()
                && max_step_displacement.is_finite()
                && max_step_displacement <= f32::MAX / 16.0)
            {
                return Err(validation::invalid(
                    "world.step.time_step",
                    InvalidValueReason::OutOfRange,
                ));
            }
        }
        for body in &self.state().storage.dirty_mass_bodies {
            if unsafe { ffi::b3Body_IsEnabled(body.into_raw()) } {
                return Err(validation::invalid(
                    "world.step.dirty_mass",
                    InvalidValueReason::InvalidCombination,
                ));
            }
        }
        if let Some(recording) = self.state().active_recording.as_deref() {
            recording.check_step_ready()?;
        }
        Ok(())
    }

    pub(super) fn drive_step(
        &mut self,
        time_step: f32,
        sub_step_count: i32,
        drive: impl FnOnce(ffi::b3WorldId, &callback_state::SharedCallbackState),
    ) -> Result<StepOutcome> {
        self.check_step_ready(time_step, sub_step_count)?;
        let next_contact_epoch = self.state().storage.prepare_contact_turnover()?;
        let owner_call_frame = callback_state::OwnerCallFrame::enter();
        let invocation = callback_state::SharedCallbackState::default();
        {
            let _call = self.enter_call()?;
            let _invocation_guard = self
                .state()
                .callbacks
                .install_invocation(invocation.clone())?;
            let recording = self.state().active_recording.as_deref();
            if let Some(recording) = recording {
                recording.begin_step()?;
            }
            drive(self.raw(), &invocation);
            if let Some(recording) = recording {
                recording.end_step();
            }

            // Native advancement is irreversible. Commit provenance before
            // projecting any callback or task failure to the caller.
            self.finish_step_provenance(next_contact_epoch);
        }
        drop(owner_call_frame);
        Ok(StepOutcome::from_post_step_result(invocation.drain()))
    }

    /// Tries to return the world gravity vector.
    #[inline]
    pub fn gravity(&self) -> Result<Vec3> {
        let _call = self.enter_world_call()?;
        Ok(Vec3::from_raw(unsafe {
            ffi::b3World_GetGravity(self.raw())
        }))
    }

    /// Tries to set the world gravity vector.
    #[inline]
    pub fn set_gravity(&mut self, gravity: impl Into<Vec3>) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let gravity = gravity.into();
        validation::vec3("world.gravity", gravity)?;
        let _call = self.enter_world_call()?;
        unsafe { ffi::b3World_SetGravity(self.raw(), gravity.into_raw()) };
        Ok(())
    }

    /// Tries to apply a radial explosion.
    pub fn explode(&mut self, explosion: &ExplosionDef) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let raw_explosion = explosion.lower()?;
        let _call = self.enter_world_call()?;
        unsafe { ffi::b3World_Explode(self.raw(), &raw_explosion) };
        Ok(())
    }

    /// Tries to return the bounds covering the current simulation.
    #[inline]
    pub fn bounds(&self) -> Result<Aabb> {
        let _call = self.enter_world_call()?;
        Ok(Aabb::from_raw(unsafe {
            ffi::b3World_GetBounds(self.raw())
        }))
    }

    /// Tries to return the current world performance profile.
    #[inline]
    pub fn profile(&self) -> Result<Profile> {
        let _call = self.enter_world_call()?;
        Ok(Profile::from_raw(unsafe {
            ffi::b3World_GetProfile(self.raw())
        }))
    }

    /// Tries to return the current world counters and allocation sizes.
    #[inline]
    pub fn counters(&self) -> Result<Counters> {
        let _call = self.enter_world_call()?;
        Ok(Counters::from_raw(unsafe {
            ffi::b3World_GetCounters(self.raw())
        }))
    }

    /// Tries to enable or disable sleeping for the entire world.
    pub fn enable_sleeping(&mut self, enabled: bool) -> Result<()> {
        let _call = self.enter_world_call()?;
        unsafe { ffi::b3World_EnableSleeping(self.raw(), enabled) };
        Ok(())
    }

    /// Tries to return whether sleeping is enabled.
    pub fn sleeping_enabled(&self) -> Result<bool> {
        let _call = self.enter_world_call()?;
        Ok(unsafe { ffi::b3World_IsSleepingEnabled(self.raw()) })
    }

    /// Tries to enable or disable continuous collision.
    pub fn enable_continuous(&mut self, enabled: bool) -> Result<()> {
        let _call = self.enter_world_call()?;
        unsafe { ffi::b3World_EnableContinuous(self.raw(), enabled) };
        Ok(())
    }

    /// Tries to return whether continuous collision is enabled.
    pub fn continuous_enabled(&self) -> Result<bool> {
        let _call = self.enter_world_call()?;
        Ok(unsafe { ffi::b3World_IsContinuousEnabled(self.raw()) })
    }

    /// Tries to set the restitution speed threshold, usually in meters per second.
    pub fn set_restitution_threshold(&mut self, value: f32) -> Result<()> {
        callback_state::check_not_in_callback()?;
        validation::nonnegative("world.restitution_threshold", value)?;
        let _call = self.enter_world_call()?;
        unsafe { ffi::b3World_SetRestitutionThreshold(self.raw(), value) };
        Ok(())
    }

    /// Tries to return the restitution speed threshold.
    pub fn restitution_threshold(&self) -> Result<f32> {
        let _call = self.enter_world_call()?;
        Ok(unsafe { ffi::b3World_GetRestitutionThreshold(self.raw()) })
    }

    /// Tries to set the collision speed threshold required to emit hit events.
    pub fn set_hit_event_threshold(&mut self, value: f32) -> Result<()> {
        callback_state::check_not_in_callback()?;
        validation::nonnegative("world.hit_event_threshold", value)?;
        let _call = self.enter_world_call()?;
        unsafe { ffi::b3World_SetHitEventThreshold(self.raw(), value) };
        Ok(())
    }

    /// Tries to return the hit-event speed threshold.
    pub fn hit_event_threshold(&self) -> Result<f32> {
        let _call = self.enter_world_call()?;
        Ok(unsafe { ffi::b3World_GetHitEventThreshold(self.raw()) })
    }

    /// Tries to set advanced contact tuning parameters.
    pub fn set_contact_tuning(
        &mut self,
        hertz: f32,
        damping_ratio: f32,
        contact_speed: f32,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        validation::nonnegative("world.contact_hertz", hertz)?;
        validation::nonnegative("world.contact_damping_ratio", damping_ratio)?;
        validation::nonnegative("world.contact_speed", contact_speed)?;
        let _call = self.enter_world_call()?;
        unsafe { ffi::b3World_SetContactTuning(self.raw(), hertz, damping_ratio, contact_speed) };
        Ok(())
    }

    /// Tries to set the contact point recycling distance.
    pub fn set_contact_recycle_distance(&mut self, distance: f32) -> Result<()> {
        callback_state::check_not_in_callback()?;
        validation::nonnegative("world.contact_recycle_distance", distance)?;
        let _call = self.enter_world_call()?;
        unsafe { ffi::b3World_SetContactRecycleDistance(self.raw(), distance) };
        Ok(())
    }

    /// Tries to return the contact point recycling distance.
    pub fn contact_recycle_distance(&self) -> Result<f32> {
        let _call = self.enter_world_call()?;
        Ok(unsafe { ffi::b3World_GetContactRecycleDistance(self.raw()) })
    }

    /// Tries to set the maximum linear speed, usually in meters per second.
    pub fn set_maximum_linear_speed(&mut self, speed: f32) -> Result<()> {
        callback_state::check_not_in_callback()?;
        validation::positive("world.maximum_linear_speed", speed)?;
        let _call = self.enter_world_call()?;
        unsafe { ffi::b3World_SetMaximumLinearSpeed(self.raw(), speed) };
        Ok(())
    }

    /// Tries to return the maximum linear speed.
    pub fn maximum_linear_speed(&self) -> Result<f32> {
        let _call = self.enter_world_call()?;
        Ok(unsafe { ffi::b3World_GetMaximumLinearSpeed(self.raw()) })
    }

    /// Tries to enable or disable constraint warm starting.
    pub fn enable_warm_starting(&mut self, enabled: bool) -> Result<()> {
        let _call = self.enter_world_call()?;
        unsafe { ffi::b3World_EnableWarmStarting(self.raw(), enabled) };
        Ok(())
    }

    /// Tries to return whether constraint warm starting is enabled.
    pub fn warm_starting_enabled(&self) -> Result<bool> {
        let _call = self.enter_world_call()?;
        Ok(unsafe { ffi::b3World_IsWarmStartingEnabled(self.raw()) })
    }

    /// Tries to enable or disable speculative contacts.
    pub fn enable_speculative(&mut self, enabled: bool) -> Result<()> {
        let _call = self.enter_world_call()?;
        unsafe { ffi::b3World_EnableSpeculative(self.raw(), enabled) };
        Ok(())
    }

    /// Tries to return the number of awake bodies in the world.
    pub fn awake_body_count(&self) -> Result<i32> {
        let _call = self.enter_world_call()?;
        Ok(unsafe { ffi::b3World_GetAwakeBodyCount(self.raw()) })
    }

    /// Tries to return the maximum capacity reached by this world.
    pub fn max_capacity(&self) -> Result<Capacity> {
        let _call = self.enter_world_call()?;
        Ok(Capacity::from_raw(unsafe {
            ffi::b3World_GetMaxCapacity(self.raw())
        }))
    }

    /// Tries to set the Box3D worker count for future simulation steps.
    pub fn set_worker_count(&mut self, count: i32) -> Result<()> {
        callback_state::check_not_in_callback()?;
        if count < 0 || count > ffi::B3_MAX_WORKERS as i32 {
            return Err(validation::invalid(
                "world.worker_count",
                InvalidValueReason::OutOfRange,
            ));
        }
        #[cfg(target_arch = "wasm32")]
        if count > 1 {
            return Err(Error::UnsupportedOnWasm);
        }
        let _call = self.enter_world_call()?;
        unsafe { ffi::b3World_SetWorkerCount(self.raw(), count) };
        Ok(())
    }

    /// Tries to return the Box3D worker count.
    pub fn worker_count(&self) -> Result<i32> {
        let _call = self.enter_world_call()?;
        Ok(unsafe { ffi::b3World_GetWorkerCount(self.raw()) })
    }

    pub fn enable_sse2_fallback(&mut self, value: bool) -> Result<()> {
        let _call = self.enter_world_call()?;
        unsafe { ffi::b3World_EnableSSE2Fallback(self.raw(), value) };
        Ok(())
    }
    pub fn enable_restitution_propagation(&mut self, value: bool) -> Result<()> {
        let _call = self.enter_world_call()?;
        unsafe { ffi::b3World_EnableRestitutionPropagation(self.raw(), value) };
        Ok(())
    }
    pub fn set_restitution_iterations(&mut self, value: i32) -> Result<()> {
        let _call = self.enter_world_call()?;
        if value < 0 {
            return Err(validation::invalid(
                "world.restitution_iterations",
                InvalidValueReason::OutOfRange,
            ));
        }
        unsafe { ffi::b3World_SetRestitutionIterations(self.raw(), value) };
        Ok(())
    }
    pub fn set_isotropic_inertia_tolerance(&mut self, value: f32) -> Result<()> {
        let _call = self.enter_world_call()?;
        validation::finite("world.isotropic_inertia_tolerance", value)?;
        unsafe { ffi::b3World_SetIsotropicInertiaTolerance(self.raw(), value) };
        Ok(())
    }
    pub fn restitution_iterations(&self) -> Result<i32> {
        let _call = self.enter_world_call()?;
        Ok(unsafe { ffi::b3World_GetRestitutionIterations(self.raw()) })
    }
    pub fn restitution_propagation_enabled(&self) -> Result<bool> {
        let _call = self.enter_world_call()?;
        Ok(unsafe { ffi::b3World_IsRestitutionPropagationEnabled(self.raw()) })
    }
    pub fn isotropic_inertia_tolerance(&self) -> Result<f32> {
        let _call = self.enter_world_call()?;
        Ok(unsafe { ffi::b3World_GetIsotropicInertiaTolerance(self.raw()) })
    }
}
