use super::convex::{Convex, MassChange};
use super::*;
use crate::error::InvalidValueReason;
use crate::query::ShapeRayHit;

impl World {
    #[allow(clippy::too_many_arguments)]
    pub fn apply_buoyancy(
        &mut self,
        shape_id: ShapeId,
        water_normal: impl Into<Vec3>,
        water_position: impl Into<Pos>,
        density: f32,
        water_velocity: impl Into<Vec3>,
        linear_drag: f32,
        angular_drag: f32,
        wake: bool,
    ) -> Result<()> {
        let _call = self.enter_shape_call(shape_id)?;
        let normal = water_normal.into();
        validation::unit_vector("buoyancy.normal", normal)?;
        let position = water_position.into().validate()?;
        let velocity = water_velocity.into().validate()?;
        validation::nonnegative("buoyancy.density", density)?;
        validation::nonnegative("buoyancy.linear_drag", linear_drag)?;
        validation::nonnegative("buoyancy.angular_drag", angular_drag)?;
        unsafe {
            ffi::b3Shape_ApplyBuoyancy(
                shape_id.into_raw(),
                normal.into_raw(),
                position.into_raw(),
                density,
                velocity.into_raw(),
                linear_drag,
                angular_drag,
                wake,
            )
        };
        Ok(())
    }

    /// Tries to destroy a shape attached to this world.
    pub fn destroy_shape(&mut self, shape_id: ShapeId, update_body_mass: bool) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let next_contact_epoch = self.state().storage.prepare_contact_turnover()?;
        let _call = self.enter_shape_call(shape_id)?;
        let body = self
            .state()
            .storage
            .resolve_body(unsafe { ffi::b3Shape_GetBody(shape_id.into_raw()) })?;
        if update_body_mass
            && unsafe { ffi::b3Body_GetType(body.into_raw()) } == BodyType::Dynamic.into_raw()
        {
            self.validate_mass_budget(body, MassChange::Remove(shape_id))?;
        }
        unsafe { ffi::b3DestroyShape(shape_id.into_raw(), update_body_mass) };
        if update_body_mass {
            self.state_mut().storage.mass_from_shapes(body);
        }
        self.state_mut()
            .storage
            .finish_contact_turnover(next_contact_epoch);
        let _backing = self.state_mut().storage.retire_shape(shape_id);
        drop(_call);
        Ok(())
    }

    /// Tries to return the shape type.
    pub fn shape_type(&self, shape_id: ShapeId) -> Result<ShapeType> {
        let _call = self.enter_shape_call(shape_id)?;
        native_shape_type(shape_id)
    }

    /// Tries to return the body that owns the shape.
    pub fn shape_body(&self, shape_id: ShapeId) -> Result<BodyId> {
        let _call = self.enter_shape_call(shape_id)?;
        let raw = unsafe { ffi::b3Shape_GetBody(shape_id.into_raw()) };
        self.state().storage.resolve_body(raw)
    }

    /// Tries to return whether the shape is configured as a sensor.
    pub fn shape_sensor(&self, shape_id: ShapeId) -> Result<bool> {
        let _call = self.enter_shape_call(shape_id)?;
        Ok(unsafe { ffi::b3Shape_IsSensor(shape_id.into_raw()) })
    }

    /// Sets the shape name. As with [`ShapeDef::name`], keep it within 255 bytes
    /// for replay portability. This Box3D decoder truncates names longer than 256 bytes.
    pub fn set_shape_name(&mut self, shape_id: ShapeId, name: impl Into<Vec<u8>>) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let name = name.into();
        validation::name_length("shape.name", name.len())?;
        let name = CString::new(name)
            .map_err(|_| validation::invalid("shape.name", InvalidValueReason::InteriorNul))?;
        let _call = self.enter_shape_call(shape_id)?;
        unsafe { ffi::b3Shape_SetName(shape_id.into_raw(), name.as_ptr()) };
        Ok(())
    }

    /// Tries to return the shape name, or an empty string when no name is set.
    pub fn shape_name(&self, shape_id: ShapeId) -> Result<String> {
        let _call = self.enter_shape_call(shape_id)?;
        let ptr = unsafe { ffi::b3Shape_GetName(shape_id.into_raw()) };
        if ptr.is_null() {
            return Ok(String::new());
        }
        Ok(unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned())
    }

    /// Tries to set the shape density, optionally updating body mass.
    pub fn set_shape_density(
        &mut self,
        shape_id: ShapeId,
        density: f32,
        update_body_mass: bool,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        validation::nonnegative("shape.density", density)?;
        let _call = self.enter_shape_call(shape_id)?;
        let raw = shape_id.into_raw();
        if update_body_mass {
            let body = self
                .state()
                .storage
                .resolve_body(unsafe { ffi::b3Shape_GetBody(raw) })?;
            let unchanged = unsafe { ffi::b3Shape_GetDensity(raw) } == density;
            if unchanged && !self.state().storage.dirty_mass_bodies.contains(&body) {
                return Ok(());
            }
            if unsafe { ffi::b3Body_GetType(body.into_raw()) } == BodyType::Dynamic.into_raw() {
                self.validate_mass_budget(body, MassChange::Density(shape_id, density))?;
            }
            if unchanged {
                // SetDensity returns early on equality, even when mass is dirty.
                unsafe { ffi::b3Body_ApplyMassFromShapes(body.into_raw()) };
            } else {
                unsafe { ffi::b3Shape_SetDensity(raw, density, true) };
            }
            self.state_mut().storage.mass_from_shapes(body);
        } else {
            unsafe { ffi::b3Shape_SetDensity(raw, density, false) };
        }
        Ok(())
    }

    /// Tries to return the shape density.
    pub fn shape_density(&self, shape_id: ShapeId) -> Result<f32> {
        let _call = self.enter_shape_call(shape_id)?;
        Ok(unsafe { ffi::b3Shape_GetDensity(shape_id.into_raw()) })
    }

    /// Tries to set the shape friction coefficient.
    pub fn set_shape_friction(&mut self, shape_id: ShapeId, friction: f32) -> Result<()> {
        callback_state::check_not_in_callback()?;
        validation::nonnegative("surface_material.friction", friction)?;
        let _call = self.enter_shape_call(shape_id)?;
        ensure_mutable_material_shape(shape_id)?;
        unsafe { ffi::b3Shape_SetFriction(shape_id.into_raw(), friction) };
        Ok(())
    }

    /// Tries to return the shape friction coefficient.
    pub fn shape_friction(&self, shape_id: ShapeId) -> Result<f32> {
        let _call = self.enter_shape_call(shape_id)?;
        Ok(unsafe { ffi::b3Shape_GetFriction(shape_id.into_raw()) })
    }

    /// Tries to set the shape restitution coefficient.
    pub fn set_shape_restitution(&mut self, shape_id: ShapeId, restitution: f32) -> Result<()> {
        callback_state::check_not_in_callback()?;
        validation::nonnegative("surface_material.restitution", restitution)?;
        let _call = self.enter_shape_call(shape_id)?;
        ensure_mutable_material_shape(shape_id)?;
        unsafe { ffi::b3Shape_SetRestitution(shape_id.into_raw(), restitution) };
        Ok(())
    }

    /// Tries to return the shape restitution coefficient.
    pub fn shape_restitution(&self, shape_id: ShapeId) -> Result<f32> {
        let _call = self.enter_shape_call(shape_id)?;
        Ok(unsafe { ffi::b3Shape_GetRestitution(shape_id.into_raw()) })
    }

    /// Tries to replace the shape's base surface material.
    pub fn set_shape_surface_material(
        &mut self,
        shape_id: ShapeId,
        material: SurfaceMaterial,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        material.validate()?;
        let _call = self.enter_shape_call(shape_id)?;
        ensure_mutable_material_shape(shape_id)?;
        unsafe { ffi::b3Shape_SetSurfaceMaterial(shape_id.into_raw(), material.into_raw()) };
        Ok(())
    }

    /// Tries to return the shape's base surface material.
    pub fn shape_surface_material(&self, shape_id: ShapeId) -> Result<SurfaceMaterial> {
        let _call = self.enter_shape_call(shape_id)?;
        Ok(SurfaceMaterial::from_raw(unsafe {
            ffi::b3Shape_GetSurfaceMaterial(shape_id.into_raw())
        }))
    }

    /// Tries to return the number of mesh material slots on the shape.
    pub fn shape_mesh_material_count(&self, shape_id: ShapeId) -> Result<i32> {
        let _call = self.enter_shape_call(shape_id)?;
        Ok(unsafe { ffi::b3Shape_GetMeshMaterialCount(shape_id.into_raw()) })
    }

    /// Tries to set a mesh material slot on the shape.
    pub fn set_shape_mesh_material(
        &mut self,
        shape_id: ShapeId,
        index: i32,
        material: SurfaceMaterial,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        material.validate()?;
        let _call = self.enter_shape_call(shape_id)?;
        ensure_mutable_material_shape(shape_id)?;
        let count = unsafe { ffi::b3Shape_GetMeshMaterialCount(shape_id.into_raw()) };
        if index < 0 || index >= count {
            return Err(validation::invalid(
                "shape.material_index",
                InvalidValueReason::OutOfRange,
            ));
        }
        unsafe { ffi::b3Shape_SetMeshMaterial(shape_id.into_raw(), material.into_raw(), index) };
        Ok(())
    }

    /// Tries to return a mesh material slot from the shape.
    pub fn shape_mesh_surface_material(
        &self,
        shape_id: ShapeId,
        index: i32,
    ) -> Result<SurfaceMaterial> {
        let _call = self.enter_shape_call(shape_id)?;
        let count = unsafe { ffi::b3Shape_GetMeshMaterialCount(shape_id.into_raw()) };
        if index < 0 || index >= count {
            return Err(validation::invalid(
                "shape.material_index",
                InvalidValueReason::OutOfRange,
            ));
        }
        Ok(SurfaceMaterial::from_raw(unsafe {
            ffi::b3Shape_GetMeshSurfaceMaterial(shape_id.into_raw(), index)
        }))
    }

    /// Tries to return the shape collision filter.
    pub fn shape_filter(&self, shape_id: ShapeId) -> Result<Filter> {
        let _call = self.enter_shape_call(shape_id)?;
        Ok(Filter::from_raw(unsafe {
            ffi::b3Shape_GetFilter(shape_id.into_raw())
        }))
    }

    /// Sets the collision filter. Changing `category_bits` requires `invoke_contacts = true`
    /// to refresh the broad-phase tree category bits used by queries.
    pub fn set_shape_filter(
        &mut self,
        shape_id: ShapeId,
        filter: Filter,
        invoke_contacts: bool,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let next_contact_epoch = invoke_contacts
            .then(|| self.state().storage.prepare_contact_turnover())
            .transpose()?;
        let _call = self.enter_shape_call(shape_id)?;
        let current = unsafe { ffi::b3Shape_GetFilter(shape_id.into_raw()) };
        if !invoke_contacts && filter.category_bits != current.categoryBits {
            return Err(validation::invalid(
                "shape.filter.category_bits",
                InvalidValueReason::InvalidCombination,
            ));
        }
        unsafe { ffi::b3Shape_SetFilter(shape_id.into_raw(), filter.into_raw(), invoke_contacts) };
        if let Some(next_epoch) = next_contact_epoch {
            self.finish_contact_turnover(next_epoch);
        }
        drop(_call);
        Ok(())
    }

    /// Tries to enable or disable begin/end sensor events for the shape.
    pub fn enable_shape_sensor_events(&mut self, shape_id: ShapeId, enabled: bool) -> Result<()> {
        let _call = self.enter_shape_call(shape_id)?;
        unsafe { ffi::b3Shape_EnableSensorEvents(shape_id.into_raw(), enabled) };
        Ok(())
    }

    /// Tries to return whether sensor events are enabled for the shape.
    pub fn shape_sensor_events_enabled(&self, shape_id: ShapeId) -> Result<bool> {
        let _call = self.enter_shape_call(shape_id)?;
        Ok(unsafe { ffi::b3Shape_AreSensorEventsEnabled(shape_id.into_raw()) })
    }

    /// Sets begin/end event reporting for newly created contacts. Existing contacts retain their flags.
    pub fn enable_shape_contact_events(&mut self, shape_id: ShapeId, enabled: bool) -> Result<()> {
        let _call = self.enter_shape_call(shape_id)?;
        unsafe { ffi::b3Shape_EnableContactEvents(shape_id.into_raw(), enabled) };
        Ok(())
    }

    /// Tries to return whether contact events are enabled for the shape.
    pub fn shape_contact_events_enabled(&self, shape_id: ShapeId) -> Result<bool> {
        let _call = self.enter_shape_call(shape_id)?;
        Ok(unsafe { ffi::b3Shape_AreContactEventsEnabled(shape_id.into_raw()) })
    }

    /// Sets pre-solve reporting for newly created discrete convex-convex contacts.
    /// Existing contacts retain their flags. CCD checks the shape flag at bullet impact.
    pub fn enable_shape_pre_solve_events(
        &mut self,
        shape_id: ShapeId,
        enabled: bool,
    ) -> Result<()> {
        let _call = self.enter_shape_call(shape_id)?;
        unsafe { ffi::b3Shape_EnablePreSolveEvents(shape_id.into_raw(), enabled) };
        Ok(())
    }

    /// Tries to return whether pre-solve callbacks are enabled for the shape.
    pub fn shape_pre_solve_events_enabled(&self, shape_id: ShapeId) -> Result<bool> {
        let _call = self.enter_shape_call(shape_id)?;
        Ok(unsafe { ffi::b3Shape_ArePreSolveEventsEnabled(shape_id.into_raw()) })
    }

    /// Tries to enable or disable hit events for the shape.
    pub fn enable_shape_hit_events(&mut self, shape_id: ShapeId, enabled: bool) -> Result<()> {
        let _call = self.enter_shape_call(shape_id)?;
        unsafe { ffi::b3Shape_EnableHitEvents(shape_id.into_raw(), enabled) };
        Ok(())
    }

    /// Tries to return whether hit events are enabled for the shape.
    pub fn shape_hit_events_enabled(&self, shape_id: ShapeId) -> Result<bool> {
        let _call = self.enter_shape_call(shape_id)?;
        Ok(unsafe { ffi::b3Shape_AreHitEventsEnabled(shape_id.into_raw()) })
    }

    /// Tries to return the shape's world-space AABB.
    pub fn shape_aabb(&self, shape_id: ShapeId) -> Result<Aabb> {
        let _call = self.enter_shape_call(shape_id)?;
        Ok(Aabb::from_raw(unsafe {
            ffi::b3Shape_GetAABB(shape_id.into_raw())
        }))
    }

    /// Tries to ray cast against a single shape.
    pub fn shape_cast_ray(
        &self,
        shape_id: ShapeId,
        origin: impl Into<Pos>,
        translation: impl Into<Vec3>,
    ) -> Result<Option<ShapeRayHit>> {
        callback_state::check_not_in_callback()?;
        let origin = origin.into().validate()?;
        let translation = translation.into().validate()?;
        let _call = self.enter_shape_call(shape_id)?;
        validation::ray_max_fraction("shape.cast_ray.max_fraction", 1.0)?;
        let body = unsafe { ffi::b3Shape_GetBody(shape_id.into_raw()) };
        let transform = WorldTransform::from_raw(unsafe { ffi::b3Body_GetTransform(body) });
        body_api::validate_local_ray(transform, origin, translation)?;
        let raw = unsafe {
            ffi::b3Shape_RayCast(
                shape_id.into_raw(),
                origin.into_raw(),
                translation.into_raw(),
            )
        };
        Ok(ShapeRayHit::from_raw(raw))
    }

    /// Tries to compute mass data for the shape.
    pub fn shape_mass_data(&self, shape_id: ShapeId) -> Result<MassData> {
        let _call = self.enter_shape_call(shape_id)?;
        Ok(MassData::from_raw(unsafe {
            ffi::b3Shape_ComputeMassData(shape_id.into_raw())
        }))
    }

    /// Returns the closest point on a sphere, capsule or convex hull to `target`.
    pub fn shape_closest_point(&self, shape_id: ShapeId, target: impl Into<Vec3>) -> Result<Vec3> {
        callback_state::check_not_in_callback()?;
        let target = target.into().validate()?;
        let _call = self.enter_shape_call(shape_id)?;
        if !matches!(
            native_shape_type(shape_id)?,
            ShapeType::Sphere | ShapeType::Capsule | ShapeType::Hull
        ) {
            return Err(validation::invalid(
                "shape.type",
                InvalidValueReason::InvalidCombination,
            ));
        }
        Ok(Vec3::from_raw(unsafe {
            ffi::b3Shape_GetClosestPoint(shape_id.into_raw(), target.into_raw())
        }))
    }

    /// Tries to collect current contacts touching the shape.
    pub fn shape_contacts(&self, shape_id: ShapeId) -> Result<Vec<ContactData>> {
        let mut out = Vec::new();
        self.shape_contacts_into(shape_id, &mut out)?;
        Ok(out)
    }

    /// Tries to write current contacts touching the shape into `out`.
    pub fn shape_contacts_into(&self, shape_id: ShapeId, out: &mut Vec<ContactData>) -> Result<()> {
        let _call = self.enter_shape_call(shape_id)?;
        let capacity =
            unsafe { ffi::b3Shape_GetContactCapacity(shape_id.into_raw()) }.max(0) as usize;
        let mut raw = self
            .state()
            .query_scratch
            .contacts
            .try_borrow_mut()
            .map_err(|_| Error::NativeFailure)?;
        unsafe {
            ffi_vec::fill_from_ffi(&mut raw, capacity, |ptr, cap| {
                ffi::b3Shape_GetContactData(shape_id.into_raw(), ptr, cap)
            })
        };
        ffi_vec::map_into_transactional(out, raw.drain(..), |raw| {
            let contact_id = self.state().storage.resolve_contact(raw.contactId)?;
            let shape_id_a = self.state().storage.resolve_shape(raw.shapeIdA)?;
            let shape_id_b = self.state().storage.resolve_shape(raw.shapeIdB)?;
            Ok(unsafe { ContactData::from_raw_parts(raw, contact_id, shape_id_a, shape_id_b) })
        })
    }

    /// Tries to collect shapes currently touching this sensor shape.
    pub fn shape_sensor_data(&self, shape_id: ShapeId) -> Result<Vec<ShapeId>> {
        let mut out = Vec::new();
        self.shape_sensor_data_into(shape_id, &mut out)?;
        Ok(out)
    }

    /// Tries to write shapes currently touching this sensor shape into `out`.
    pub fn shape_sensor_data_into(&self, shape_id: ShapeId, out: &mut Vec<ShapeId>) -> Result<()> {
        let _call = self.enter_shape_call(shape_id)?;
        let capacity =
            unsafe { ffi::b3Shape_GetSensorCapacity(shape_id.into_raw()) }.max(0) as usize;
        let mut raw = self
            .state()
            .query_scratch
            .shapes
            .try_borrow_mut()
            .map_err(|_| Error::NativeFailure)?;
        unsafe {
            ffi_vec::fill_from_ffi(&mut raw, capacity, |ptr: *mut ffi::b3ShapeId, cap| {
                ffi::b3Shape_GetSensorData(shape_id.into_raw(), ptr, cap)
            })
        };
        // overlaps2 is the previous step's snapshot. A visitor can retire before the next step.
        ffi_vec::replace_by_appending(out, |out| {
            out.try_reserve(raw.len())
                .map_err(|_| Error::AllocationFailed)?;
            out.extend(
                raw.drain(..)
                    .filter_map(|id| self.state().storage.resolve_shape(id).ok()),
            );
            Ok(())
        })
    }

    /// Tries to apply aerodynamic wind forces to a shape.
    pub fn apply_shape_wind(
        &mut self,
        shape_id: ShapeId,
        wind: impl Into<Vec3>,
        drag: f32,
        lift: f32,
        wake: bool,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let wind = wind.into();
        validation::vec3("shape.wind", wind)?;
        validation::nonnegative("shape.wind_drag", drag)?;
        validation::nonnegative("shape.wind_lift", lift)?;
        let _call = self.enter_shape_call(shape_id)?;
        unsafe { ffi::b3Shape_ApplyWind(shape_id.into_raw(), wind.into_raw(), drag, lift, wake) };
        Ok(())
    }

    /// Tries to return the sphere geometry for a sphere shape.
    pub fn shape_sphere(&self, shape_id: ShapeId) -> Result<Sphere> {
        let _call = self.enter_shape_call(shape_id)?;
        ensure_shape_type(shape_id, ShapeType::Sphere)?;
        Ok(Sphere::from_raw(unsafe {
            ffi::b3Shape_GetSphere(shape_id.into_raw())
        }))
    }

    /// Tries to return the capsule geometry for a capsule shape.
    pub fn shape_capsule(&self, shape_id: ShapeId) -> Result<Capsule> {
        let _call = self.enter_shape_call(shape_id)?;
        ensure_shape_type(shape_id, ShapeType::Capsule)?;
        Ok(Capsule::from_raw(unsafe {
            ffi::b3Shape_GetCapsule(shape_id.into_raw())
        }))
    }

    /// Tries to borrow hull geometry from a hull shape.
    ///
    /// The returned view is tied to `&self` and must not outlive the owning
    /// world or shape.
    pub fn shape_hull(&self, shape_id: ShapeId) -> Result<ShapeHull<'_>> {
        let _call = self.enter_shape_call(shape_id)?;
        ensure_shape_type(shape_id, ShapeType::Hull)?;
        let raw = unsafe { ffi::b3Shape_GetHull(shape_id.into_raw()) };
        unsafe { raw.as_ref() }
            .map(ShapeHull::from_raw)
            .ok_or(Error::NativeFailure)
    }

    /// Tries to borrow mesh geometry from a mesh shape.
    ///
    /// The returned view is tied to `&self` and must not outlive the owning
    /// world or shape.
    pub fn shape_mesh(&self, shape_id: ShapeId) -> Result<ShapeMesh<'_>> {
        let _call = self.enter_shape_call(shape_id)?;
        ensure_shape_type(shape_id, ShapeType::Mesh)?;
        ShapeMesh::from_raw(unsafe { ffi::b3Shape_GetMesh(shape_id.into_raw()) })
            .ok_or(Error::NativeFailure)
    }

    /// Tries to borrow height-field geometry from a height-field shape.
    ///
    /// The returned view is tied to `&self` and must not outlive the owning
    /// world or shape.
    pub fn shape_height_field(&self, shape_id: ShapeId) -> Result<ShapeHeightField<'_>> {
        let _call = self.enter_shape_call(shape_id)?;
        ensure_shape_type(shape_id, ShapeType::HeightField)?;
        let raw = unsafe { ffi::b3Shape_GetHeightField(shape_id.into_raw()) };
        unsafe { raw.as_ref() }
            .map(ShapeHeightField::from_raw)
            .ok_or(Error::NativeFailure)
    }

    /// Tries to borrow the compound resource backing a compound shape.
    ///
    /// The returned reference is the Rust sidecar that keeps Box3D's native
    /// compound allocation alive for this shape. It is tied to `&self` and
    /// becomes invalid if the shape is destroyed or replaced.
    pub fn shape_compound(&self, shape_id: ShapeId) -> Result<&Compound> {
        let _call = self.enter_shape_call(shape_id)?;
        ensure_shape_type(shape_id, ShapeType::Compound)?;
        match self.state().storage.shape_resource(shape_id) {
            Some(ShapeResource::Compound { _data })
                if _data.as_ptr() == unsafe { ffi::b3Shape_GetCompound(shape_id.into_raw()) } =>
            {
                Ok(_data)
            }
            _ => Err(Error::NativeFailure),
        }
    }

    /// Tries to replace a shape's geometry with a sphere.
    pub fn set_shape_sphere(&mut self, shape_id: ShapeId, sphere: &Sphere) -> Result<()> {
        callback_state::check_not_in_callback()?;
        sphere.validate()?;
        let next_contact_epoch = self.state().storage.prepare_contact_turnover()?;
        let _call = self.enter_shape_call(shape_id)?;
        ensure_mutable_material_shape(shape_id)?;
        Convex::Sphere(*sphere.raw())
            .validate_proxy(unsafe { ffi::b3Shape_GetBody(shape_id.into_raw()) })?;
        unsafe { ffi::b3Shape_SetSphere(shape_id.into_raw(), sphere.raw()) };
        self.state_mut()
            .storage
            .finish_contact_turnover(next_contact_epoch);
        let _backing = self.state_mut().storage.clear_shape_resource(shape_id);
        drop(_call);
        Ok(())
    }

    /// Tries to replace a shape's geometry with a capsule.
    pub fn set_shape_capsule(&mut self, shape_id: ShapeId, capsule: &Capsule) -> Result<()> {
        callback_state::check_not_in_callback()?;
        capsule.validate()?;
        let next_contact_epoch = self.state().storage.prepare_contact_turnover()?;
        let _call = self.enter_shape_call(shape_id)?;
        ensure_mutable_material_shape(shape_id)?;
        Convex::Capsule(*capsule.raw())
            .validate_proxy(unsafe { ffi::b3Shape_GetBody(shape_id.into_raw()) })?;
        unsafe { ffi::b3Shape_SetCapsule(shape_id.into_raw(), capsule.raw()) };
        self.state_mut()
            .storage
            .finish_contact_turnover(next_contact_epoch);
        let _backing = self.state_mut().storage.clear_shape_resource(shape_id);
        drop(_call);
        Ok(())
    }

    /// Tries to replace a shape's geometry with an owned hull.
    pub fn set_shape_hull(&mut self, shape_id: ShapeId, hull: &Hull) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let next_contact_epoch = self.state().storage.prepare_contact_turnover()?;
        let _call = self.enter_shape_call(shape_id)?;
        ensure_mutable_material_shape(shape_id)?;
        Convex::Hull(hull.as_hull_data())
            .validate_proxy(unsafe { ffi::b3Shape_GetBody(shape_id.into_raw()) })?;
        unsafe { ffi::b3Shape_SetHull(shape_id.into_raw(), hull.as_ptr()) };
        self.state_mut()
            .storage
            .finish_contact_turnover(next_contact_epoch);
        let _backing = self.state_mut().storage.clear_shape_resource(shape_id);
        drop(_call);
        Ok(())
    }

    /// Tries to replace a static shape's geometry with an owned mesh.
    pub fn set_shape_mesh(
        &mut self,
        shape_id: ShapeId,
        mesh: MeshData,
        scale: impl Into<Vec3>,
    ) -> Result<()> {
        callback_state::check_not_in_callback()?;
        let scale = validate_mesh_scale(scale.into())?;
        let mesh_ptr = mesh.as_ptr();
        let next_contact_epoch = self.state().storage.prepare_contact_turnover()?;
        let _call = self.enter_shape_call(shape_id)?;
        let body = unsafe { ffi::b3Shape_GetBody(shape_id.into_raw()) };
        match BodyType::from_raw(unsafe { ffi::b3Body_GetType(body) }) {
            Some(BodyType::Static) => {}
            Some(_) => {
                return Err(validation::invalid(
                    "mesh_shape.body_type",
                    InvalidValueReason::InvalidCombination,
                ));
            }
            None => return Err(Error::NativeFailure),
        }
        ensure_mutable_material_shape(shape_id)?;
        validate_proxy(unsafe { ffi::b3Body_GetTransform(body) }, |xf| unsafe {
            ffi::b3ComputeMeshAABB(mesh_ptr, xf, scale.into_raw())
        })?;
        unsafe { ffi::b3Shape_SetMesh(shape_id.into_raw(), mesh_ptr, scale.into_raw()) };
        self.state_mut()
            .storage
            .finish_contact_turnover(next_contact_epoch);
        let _backing = self
            .state_mut()
            .storage
            .replace_shape_resource(shape_id, ShapeResource::Mesh { _data: mesh });
        drop(_call);
        Ok(())
    }
}

pub(super) fn native_shape_type(shape_id: ShapeId) -> Result<ShapeType> {
    ShapeType::from_raw(unsafe { ffi::b3Shape_GetType(shape_id.into_raw()) })
        .ok_or(Error::NativeFailure)
}

fn ensure_shape_type(shape_id: ShapeId, expected: ShapeType) -> Result<()> {
    if native_shape_type(shape_id)? != expected {
        return Err(validation::invalid(
            "shape.type",
            InvalidValueReason::InvalidCombination,
        ));
    }
    Ok(())
}

fn ensure_mutable_material_shape(shape_id: ShapeId) -> Result<()> {
    if native_shape_type(shape_id)? == ShapeType::Compound {
        return Err(validation::invalid(
            "shape.type",
            InvalidValueReason::InvalidCombination,
        ));
    }
    Ok(())
}

/// Mirror b3ComputeFatShapeAABB, then allow for the largest margin used by
/// either proxy creation or a later MoveProxy (including static bodies).
pub(super) fn validate_proxy(
    transform: ffi::b3WorldTransform,
    compute: impl FnOnce(ffi::b3Transform) -> ffi::b3AABB,
) -> Result<()> {
    let abi = validation::native_abi();
    #[cfg(not(feature = "double-precision"))]
    let bounds = compute(transform);
    #[cfg(feature = "double-precision")]
    let bounds = compute(ffi::b3Transform {
        p: Vec3::ZERO.into_raw(),
        q: transform.q,
    });
    let lo = bounds.lowerBound;
    let hi = bounds.upperBound;
    let p = transform.p;
    let units = validation::length_units_per_meter()?;
    let distance = abi.speculative_distance(units);
    let margin = abi.aabb_margin(units).max(distance);
    for (lower, upper, _origin) in [(lo.x, hi.x, p.x), (lo.y, hi.y, p.y), (lo.z, hi.z, p.z)] {
        let lower = lower - distance;
        let upper = upper + distance;
        #[cfg(feature = "double-precision")]
        let (lower, upper) = {
            // b3OffsetAABB rounds each endpoint outwards on the float tree.
            let low = _origin + f64::from(lower);
            let high = _origin + f64::from(upper);
            let l = low as f32;
            let h = high as f32;
            (
                if f64::from(l) > low { l.next_down() } else { l },
                if f64::from(h) < high { h.next_up() } else { h },
            )
        };
        let span = (upper + margin) - (lower - margin);
        if !span.is_finite() || !(0.0..abi.huge(units)).contains(&span) {
            return Err(validation::invalid(
                "shape.aabb",
                InvalidValueReason::OutOfRange,
            ));
        }
    }
    Ok(())
}

pub(super) fn validate_attached_shape(id: ShapeId, transform: ffi::b3WorldTransform) -> Result<()> {
    let raw = id.into_raw();
    let kind = native_shape_type(id)?;
    // The body call keeps live shape backing valid for the matching union arm.
    validate_proxy(transform, |xf| unsafe {
        match kind {
            ShapeType::Sphere => ffi::b3ComputeSphereAABB(&ffi::b3Shape_GetSphere(raw), xf),
            ShapeType::Capsule => ffi::b3ComputeCapsuleAABB(&ffi::b3Shape_GetCapsule(raw), xf),
            ShapeType::Hull => ffi::b3ComputeHullAABB(ffi::b3Shape_GetHull(raw), xf),
            ShapeType::Mesh => {
                let mesh = ffi::b3Shape_GetMesh(raw);
                ffi::b3ComputeMeshAABB(mesh.data, xf, mesh.scale)
            }
            ShapeType::HeightField => {
                ffi::b3ComputeHeightFieldAABB(ffi::b3Shape_GetHeightField(raw), xf)
            }
            ShapeType::Compound => ffi::b3ComputeCompoundAABB(ffi::b3Shape_GetCompound(raw), xf),
        }
    })
}
