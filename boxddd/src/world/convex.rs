use super::*;
use crate::error::InvalidValueReason;

#[derive(Clone, Copy)]
pub(super) enum Convex<'a> {
    Sphere(ffi::b3Sphere),
    Capsule(ffi::b3Capsule),
    Hull(&'a ffi::b3HullData),
}

fn distance_squared(a: ffi::b3Vec3, b: ffi::b3Vec3) -> f32 {
    let (x, y, z) = (a.x - b.x, a.y - b.y, a.z - b.z);
    x * x + y * y + z * z
}

impl Convex<'_> {
    // b3CreateCapsuleShape substitutes a sphere for short segments.
    pub(super) fn new_capsule(capsule: &Capsule) -> Result<Self> {
        let c = *capsule.raw();
        let slop = validation::native_abi().linear_slop(validation::length_units_per_meter()?);
        let (a, b) = (c.center1, c.center2);
        if distance_squared(a, b) <= slop * slop {
            Ok(Self::Sphere(ffi::b3Sphere {
                center: ffi::b3Vec3 {
                    x: 0.5 * a.x + 0.5 * b.x,
                    y: 0.5 * a.y + 0.5 * b.y,
                    z: 0.5 * a.z + 0.5 * b.z,
                },
                radius: c.radius,
            }))
        } else {
            Ok(Self::Capsule(c))
        }
    }

    pub(super) fn validate_rotation(self) -> Result<()> {
        let abi = validation::native_abi();
        let units = validation::length_units_per_meter()?;
        let diameter = match self {
            Self::Sphere(s) => 2.0 * s.radius,
            Self::Capsule(c) => distance_squared(c.center1, c.center2).sqrt() + 2.0 * c.radius,
            // b3ComputeHullAABB rotates the local bounding box, so its diagonal
            // bounds every projected width, including empty corners.
            Self::Hull(h) => distance_squared(h.aabb.lowerBound, h.aabb.upperBound).sqrt(),
        };
        let span = diameter + 2.0 * (abi.aabb_margin(units) + abi.speculative_distance(units));
        if !(0.0..abi.huge(units)).contains(&span) {
            return Err(validation::invalid(
                "shape.aabb",
                InvalidValueReason::OutOfRange,
            ));
        }
        Ok(())
    }

    pub(super) fn validate_proxy(self, body: ffi::b3BodyId) -> Result<()> {
        if unsafe { ffi::b3Body_GetType(body) } != BodyType::Static.into_raw() {
            self.validate_rotation()?;
        }
        let transform = unsafe { ffi::b3Body_GetTransform(body) };
        shape_api::validate_proxy(transform, |xf| unsafe {
            match self {
                Self::Sphere(s) => ffi::b3ComputeSphereAABB(&s, xf),
                Self::Capsule(c) => ffi::b3ComputeCapsuleAABB(&c, xf),
                Self::Hull(h) => ffi::b3ComputeHullAABB(h, xf),
            }
        })
    }

    pub(super) fn mass(self, density: f32) -> MassData {
        if density == 0.0 {
            return MassData::default();
        }
        MassData::from_raw(unsafe {
            match self {
                Self::Sphere(s) => ffi::b3ComputeSphereMass(&s, density),
                Self::Capsule(c) => ffi::b3ComputeCapsuleMass(&c, density),
                Self::Hull(h) => ffi::b3ComputeHullMass(h, density),
            }
        })
    }
}

pub(super) enum MassChange {
    Recompute,
    Attach(MassData),
    Density(ShapeId, f32),
    Remove(ShapeId),
}

impl World {
    pub(super) fn attached_convex(&self, id: ShapeId) -> Result<Convex<'_>> {
        let raw = self.state().storage.authorize_shape(id)?;
        // The world borrow pins the shape and its backing for the returned view.
        unsafe {
            match shape_api::native_shape_type(id)? {
                ShapeType::Sphere => Ok(Convex::Sphere(ffi::b3Shape_GetSphere(raw))),
                ShapeType::Capsule => Ok(Convex::Capsule(ffi::b3Shape_GetCapsule(raw))),
                ShapeType::Hull => Ok(Convex::Hull(
                    ffi::b3Shape_GetHull(raw)
                        .as_ref()
                        .ok_or(Error::NativeFailure)?,
                )),
                _ => Err(validation::invalid(
                    "body.type",
                    InvalidValueReason::InvalidCombination,
                )),
            }
        }
    }

    /// Mirror b3UpdateBodyMassData in native list order, including the new head.
    pub(super) fn validate_mass_budget(&self, body: BodyId, change: MassChange) -> Result<()> {
        // The sidecar is a HashSet. Only GetShapes preserves the native
        // accumulation order for rounding-sensitive sums.
        let shapes = self.body_shapes(body)?;
        let mut parts = Vec::new();
        parts
            .try_reserve(shapes.len())
            .map_err(|_| Error::AllocationFailed)?;
        for id in shapes {
            let part = match change {
                MassChange::Remove(target) if id == target => continue,
                MassChange::Density(target, density) if id == target => {
                    self.attached_convex(id)?.mass(density)
                }
                _ => {
                    if unsafe { ffi::b3Shape_GetDensity(id.into_raw()) } == 0.0 {
                        continue;
                    }
                    MassData::from_raw(unsafe { ffi::b3Shape_ComputeMassData(id.into_raw()) })
                }
            };
            parts.push(part);
        }
        let head = match change {
            MassChange::Attach(mass) => Some(mass),
            _ => None,
        };
        let masses = head.iter().chain(&parts);
        let mut total = MassData::default();
        for part in masses.clone() {
            part.validate()?;
            total.mass += part.mass;
            total.center.x += part.mass * part.center.x;
            total.center.y += part.mass * part.center.y;
            total.center.z += part.mass * part.center.z;
        }
        validation::nonnegative("body.mass", total.mass)?;
        if total.mass > 0.0 {
            let inv = 1.0 / total.mass;
            total.center.x *= inv;
            total.center.y *= inv;
            total.center.z *= inv;
        }
        validation::vec3("body.mass_center", total.center)?;
        for part in masses.filter(|p| p.mass > 0.0) {
            let offset = Vec3::new(
                total.center.x - part.center.x,
                total.center.y - part.center.y,
                total.center.z - part.center.z,
            );
            let shift = Matrix3::from_raw(unsafe { ffi::b3Steiner(part.mass, offset.into_raw()) });
            let t = &mut total.inertia;
            for (col, local, delta) in [
                (&mut t.cx, part.inertia.cx, shift.cx),
                (&mut t.cy, part.inertia.cy, shift.cy),
                (&mut t.cz, part.inertia.cz, shift.cz),
            ] {
                col.x += local.x + delta.x;
                col.y += local.y + delta.y;
                col.z += local.z + delta.z;
            }
        }
        total.validate()?;
        body_api::validate_mass_center_velocity_shift(body.into_raw(), total.center)
    }
}
