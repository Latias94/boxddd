//! Borrowed access to live resources. The world borrow prevents destruction
//! or replacement of the resource while the view is in use.
use super::*;
use crate::{
    Axis, BodyCastHit, BodyClosestPoint, JointTuning, JointType, MoverPlane, QueryFilter,
    ShapeCastInput, ShapeProxy, ShapeRayHit, Transform,
};
use std::ops::{Deref, DerefMut};

// Keep one implementation of native validation, callback admission and error
// handling. Shared operations are also available through an exclusive view.
macro_rules! view {
    ($view:ident, $shared:ident, $exclusive:ident, $id:ident, $get:ident, $get_mut:ident, $enter:ident,
        read { $($(#[$read_doc:meta])* $read:ident($($arg:ident:$ty:ty),*) -> $out:ty = $source:ident;)* }
        write { $($(#[$write_doc:meta])* $write:ident($($param:ident:$input:ty),*) -> $result:ty = $target:ident;)* }
    ) => {
        #[derive(Debug)]
        pub struct $view<W> {
            world: W,
            id: $id,
        }

        #[doc = concat!("Shared access to a live [`", stringify!($id), "`].")]
        pub type $shared<'a> = $view<&'a World>;
        #[doc = concat!("Exclusive access to a live [`", stringify!($id), "`].")]
        pub type $exclusive<'a> = $view<&'a mut World>;

        impl World {
            #[doc = concat!("Checks ownership and borrows a [`", stringify!($shared), "`].")]
            pub fn $get(&self, id: $id) -> Result<$shared<'_>> {
                let _call = self.$enter(id)?;
                Ok($view { world: self, id })
            }

            #[doc = concat!("Checks ownership and borrows a [`", stringify!($exclusive), "`].")]
            pub fn $get_mut(&mut self, id: $id) -> Result<$exclusive<'_>> {
                let _call = self.$enter(id)?;
                Ok($view { world: self, id })
            }
        }

        impl<W: Deref<Target = World>> $view<W> {
            /// Returns the owner-scoped identifier for this resource.
            pub fn id(&self) -> $id {
                self.id
            }

            $(
                #[doc = concat!("See [`World::", stringify!($source), "`].")]
                $(#[$read_doc])*
                pub fn $read(&self, $($arg: $ty),*) -> Result<$out> {
                    self.world.$source(self.id, $($arg),*)
                }
            )*
        }

        impl<W: DerefMut<Target = World>> $view<W> {
            $(
                #[doc = concat!("See [`World::", stringify!($target), "`].")]
                #[allow(clippy::too_many_arguments)]
                $(#[$write_doc])*
                pub fn $write(&mut self, $($param: $input),*) -> Result<$result> {
                    self.world.$target(self.id, $($param),*)
                }
            )*
        }
    }
}

view! {
    BodyView, BodyRef, BodyMut, BodyId, body, body_mut, enter_body_call,
    read {
        safety_factor() -> f32 = body_safety_factor;
        is_fixed_rotation() -> bool = body_is_fixed_rotation;
        time_of_impact_mover(origin: impl Into<Pos>, mover: &Capsule, translation: impl Into<Vec3>, filter: QueryFilter, start: WorldTransform, end: WorldTransform) -> Option<BodyToiHit> = body_time_of_impact_mover;
        position() -> Pos = body_position;
        rotation() -> Quat = body_rotation;
        transform() -> WorldTransform = body_transform;
        kind() -> BodyType = body_type;
        name() -> Option<String> = body_name;
        fast_rotation_allowed() -> bool = body_fast_rotation_allowed;
        local_point(world_point: impl Into<Pos>) -> Vec3 = body_local_point;
        world_point(local_point: impl Into<Vec3>) -> Pos = body_world_point;
        local_vector(world_vector: impl Into<Vec3>) -> Vec3 = body_local_vector;
        world_vector(local_vector: impl Into<Vec3>) -> Vec3 = body_world_vector;
        local_point_velocity(local_point: impl Into<Vec3>) -> Vec3 = body_local_point_velocity;
        world_point_velocity(world_point: impl Into<Pos>) -> Vec3 = body_world_point_velocity;
        linear_velocity() -> Vec3 = body_linear_velocity;
        angular_velocity() -> Vec3 = body_angular_velocity;
        mass() -> f32 = body_mass;
        local_rotational_inertia() -> Matrix3 = body_local_rotational_inertia;
        inverse_mass() -> f32 = body_inverse_mass;
        world_inverse_rotational_inertia() -> Matrix3 = body_world_inverse_rotational_inertia;
        local_center_of_mass() -> Vec3 = body_local_center_of_mass;
        world_center_of_mass() -> Pos = body_world_center_of_mass;
        mass_data() -> MassData = body_mass_data;
        linear_damping() -> f32 = body_linear_damping;
        angular_damping() -> f32 = body_angular_damping;
        gravity_scale() -> f32 = body_gravity_scale;
        is_awake() -> bool = body_awake;
        sleep_enabled() -> bool = body_sleep_enabled;
        sleep_threshold() -> f32 = body_sleep_threshold;
        is_enabled() -> bool = body_enabled;
        is_bullet() -> bool = body_bullet;
        contact_recycling_enabled() -> bool = body_contact_recycling_enabled;
        aabb() -> Aabb = body_aabb;
        closest_point(target: impl Into<Vec3>) -> BodyClosestPoint = body_closest_point;
        cast_ray(origin: impl Into<Pos>, translation: impl Into<Vec3>, filter: QueryFilter) -> Option<BodyCastHit> = body_cast_ray;
        cast_ray_with_transform(origin: impl Into<Pos>, translation: impl Into<Vec3>, filter: QueryFilter, body_transform: WorldTransform) -> Option<BodyCastHit> = body_cast_ray_with_transform;
        cast_ray_with_options(origin: impl Into<Pos>, translation: impl Into<Vec3>, filter: QueryFilter, max_fraction: f32, body_transform: WorldTransform) -> Option<BodyCastHit> = body_cast_ray_with_options;
        cast_shape(origin: impl Into<Pos>, input: ShapeCastInput, filter: QueryFilter) -> Option<BodyCastHit> = body_cast_shape;
        cast_shape_with_transform(origin: impl Into<Pos>, input: ShapeCastInput, filter: QueryFilter, body_transform: WorldTransform) -> Option<BodyCastHit> = body_cast_shape_with_transform;
        overlap_shape(origin: impl Into<Pos>, proxy: &ShapeProxy, filter: QueryFilter) -> bool = body_overlap_shape;
        overlap_shape_with_transform(origin: impl Into<Pos>, proxy: &ShapeProxy, filter: QueryFilter, body_transform: WorldTransform) -> bool = body_overlap_shape_with_transform;
        collide_mover(origin: impl Into<Pos>, mover: &Capsule, filter: QueryFilter) -> Vec<MoverPlane> = body_collide_mover;
        collide_mover_with_transform(origin: impl Into<Pos>, mover: &Capsule, filter: QueryFilter, body_transform: WorldTransform) -> Vec<MoverPlane> = body_collide_mover_with_transform;
        collide_mover_into_with_transform(origin: impl Into<Pos>, mover: &Capsule, filter: QueryFilter, body_transform: WorldTransform, out: &mut Vec<MoverPlane>) -> () = body_collide_mover_into_with_transform;
        shapes() -> Vec<ShapeId> = body_shapes;
        shapes_into(out: &mut Vec<ShapeId>) -> () = body_shapes_into;
        joints() -> Vec<JointId> = body_joints;
        joints_into(out: &mut Vec<JointId>) -> () = body_joints_into;
        contacts() -> Vec<ContactData> = body_contacts;
        contacts_into(out: &mut Vec<ContactData>) -> () = body_contacts_into;
    }
    write {
        set_safety_factor(factor: f32) -> () = set_body_safety_factor;
        set_fixed_rotation(fixed: bool) -> () = set_body_fixed_rotation;
        set_type(body_type: BodyType) -> () = set_body_type;
        set_name(name: impl Into<Vec<u8>>) -> () = set_body_name;
        set_fast_rotation_allowed(allowed: bool) -> () = set_body_fast_rotation_allowed;
        set_transform(position: impl Into<Pos>, rotation: Quat) -> () = set_body_transform;
        set_target_transform(target: WorldTransform, time_step: f32, wake: bool) -> () = set_body_target_transform;
        set_linear_velocity(velocity: impl Into<Vec3>) -> () = set_body_linear_velocity;
        set_angular_velocity(velocity: impl Into<Vec3>) -> () = set_body_angular_velocity;
        apply_force(force: impl Into<Vec3>, point: impl Into<Pos>, wake: bool) -> () = apply_force;
        apply_force_to_center(force: impl Into<Vec3>, wake: bool) -> () = apply_force_to_center;
        apply_torque(torque: impl Into<Vec3>, wake: bool) -> () = apply_torque;
        apply_linear_impulse(impulse: impl Into<Vec3>, point: impl Into<Pos>, wake: bool) -> () = apply_linear_impulse;
        apply_linear_impulse_to_center(impulse: impl Into<Vec3>, wake: bool) -> () = apply_linear_impulse_to_center;
        apply_angular_impulse(impulse: impl Into<Vec3>, wake: bool) -> () = apply_angular_impulse;
        set_mass_data(mass_data: MassData) -> () = set_body_mass_data;
        apply_mass_from_shapes() -> () = apply_mass_from_shapes;
        set_linear_damping(damping: f32) -> () = set_body_linear_damping;
        set_angular_damping(damping: f32) -> () = set_body_angular_damping;
        set_gravity_scale(scale: f32) -> () = set_body_gravity_scale;
        set_awake(awake: bool) -> () = set_body_awake;
        enable_sleep(enabled: bool) -> () = enable_body_sleep;
        set_sleep_threshold(threshold: f32) -> () = set_body_sleep_threshold;
        enable() -> () = enable_body;
        disable() -> () = disable_body;
        set_bullet(bullet: bool) -> () = set_body_bullet;
        enable_contact_recycling(enabled: bool) -> () = enable_body_contact_recycling;
        enable_hit_events(enabled: bool) -> () = enable_body_hit_events;
    }
}

view! {
    ShapeView, ShapeRef, ShapeMut, ShapeId, shape, shape_mut, enter_shape_call,
    read {
        kind() -> ShapeType = shape_type;
        body() -> BodyId = shape_body;
        is_sensor() -> bool = shape_sensor;
        name() -> String = shape_name;
        density() -> f32 = shape_density;
        friction() -> f32 = shape_friction;
        restitution() -> f32 = shape_restitution;
        surface_material() -> SurfaceMaterial = shape_surface_material;
        mesh_material_count() -> i32 = shape_mesh_material_count;
        mesh_surface_material(index: i32) -> SurfaceMaterial = shape_mesh_surface_material;
        filter() -> Filter = shape_filter;
        sensor_events_enabled() -> bool = shape_sensor_events_enabled;
        contact_events_enabled() -> bool = shape_contact_events_enabled;
        pre_solve_events_enabled() -> bool = shape_pre_solve_events_enabled;
        hit_events_enabled() -> bool = shape_hit_events_enabled;
        aabb() -> Aabb = shape_aabb;
        cast_ray(origin: impl Into<Pos>, translation: impl Into<Vec3>) -> Option<ShapeRayHit> = shape_cast_ray;
        mass_data() -> MassData = shape_mass_data;
        closest_point(target: impl Into<Vec3>) -> Vec3 = shape_closest_point;
        contacts() -> Vec<ContactData> = shape_contacts;
        contacts_into(out: &mut Vec<ContactData>) -> () = shape_contacts_into;
        sensor_data() -> Vec<ShapeId> = shape_sensor_data;
        sensor_data_into(out: &mut Vec<ShapeId>) -> () = shape_sensor_data_into;
        sphere() -> Sphere = shape_sphere;
        capsule() -> Capsule = shape_capsule;
        hull() -> ShapeHull<'_> = shape_hull;
        mesh() -> ShapeMesh<'_> = shape_mesh;
        height_field() -> ShapeHeightField<'_> = shape_height_field;
        compound() -> &Compound = shape_compound;
    }
    write {
        apply_buoyancy(water_normal: impl Into<Vec3>, water_position: impl Into<Pos>, density: f32, water_velocity: impl Into<Vec3>, linear_drag: f32, angular_drag: f32, wake: bool) -> () = apply_buoyancy;
        set_name(name: impl Into<Vec<u8>>) -> () = set_shape_name;
        set_density(density: f32, update_body_mass: bool) -> () = set_shape_density;
        set_friction(friction: f32) -> () = set_shape_friction;
        set_restitution(restitution: f32) -> () = set_shape_restitution;
        set_surface_material(material: SurfaceMaterial) -> () = set_shape_surface_material;
        set_mesh_material(index: i32, material: SurfaceMaterial) -> () = set_shape_mesh_material;
        set_filter(filter: Filter, invoke_contacts: bool) -> () = set_shape_filter;
        enable_sensor_events(enabled: bool) -> () = enable_shape_sensor_events;
        enable_contact_events(enabled: bool) -> () = enable_shape_contact_events;
        enable_pre_solve_events(enabled: bool) -> () = enable_shape_pre_solve_events;
        enable_hit_events(enabled: bool) -> () = enable_shape_hit_events;
        apply_wind(wind: impl Into<Vec3>, drag: f32, lift: f32, wake: bool) -> () = apply_shape_wind;
        set_sphere(sphere: &Sphere) -> () = set_shape_sphere;
        set_capsule(capsule: &Capsule) -> () = set_shape_capsule;
        set_hull(hull: &Hull) -> () = set_shape_hull;
        set_mesh(mesh: MeshData, scale: impl Into<Vec3>) -> () = set_shape_mesh;
    }
}

view! {
    JointView, JointRef, JointMut, JointId, joint, joint_mut, enter_joint_call,
    read {
        distance_length() -> f32 = distance_joint_length;
        distance_spring_enabled() -> bool = distance_joint_spring_enabled;
        distance_spring_force_range() -> (f32, f32) = distance_joint_spring_force_range;
        distance_spring_hertz() -> f32 = distance_joint_spring_hertz;
        distance_spring_damping_ratio() -> f32 = distance_joint_spring_damping_ratio;
        distance_limit_enabled() -> bool = distance_joint_limit_enabled;
        distance_min_length() -> f32 = distance_joint_min_length;
        distance_max_length() -> f32 = distance_joint_max_length;
        distance_current_length() -> f32 = distance_joint_current_length;
        distance_motor_enabled() -> bool = distance_joint_motor_enabled;
        distance_motor_speed() -> f32 = distance_joint_motor_speed;
        distance_max_motor_force() -> f32 = distance_joint_max_motor_force;
        distance_motor_force() -> f32 = distance_joint_motor_force;
        is_awake() -> bool = joint_is_awake;
        motion_lock_linear_lock_enabled(axis: Axis) -> bool = motion_lock_joint_linear_lock_enabled;
        /// The angular lock constrains joint frame A's X and Y axes and leaves Z rotation free.
        motion_lock_angular_lock_enabled() -> bool = motion_lock_joint_angular_lock_enabled;
        mover_linear_velocity() -> Vec3 = mover_joint_linear_velocity;
        mover_max_velocity_force() -> f32 = mover_joint_max_velocity_force;
        pogo_rest_length() -> f32 = pogo_joint_rest_length;
        pogo_spring_hertz() -> f32 = pogo_joint_spring_hertz;
        pogo_spring_damping_ratio() -> f32 = pogo_joint_spring_damping_ratio;
        pogo_max_tension_force() -> f32 = pogo_joint_max_tension_force;
        pogo_max_compression_force() -> f32 = pogo_joint_max_compression_force;
        pogo_normal() -> Vec3 = pogo_joint_normal;
        pogo_current_length() -> f32 = pogo_joint_current_length;
        pogo_current_speed() -> f32 = pogo_joint_current_speed;
        pogo_impulse() -> f32 = pogo_joint_impulse;
        tire_normal() -> Vec3 = tire_joint_normal;
        tire_brake_force() -> f32 = tire_joint_brake_force;
        tire_suspension_length() -> f32 = tire_joint_suspension_length;
        tire_normal_force() -> f32 = tire_joint_normal_force;
        tire_lateral_force() -> f32 = tire_joint_lateral_force;
        tire_rolling_force() -> f32 = tire_joint_rolling_force;
        tire_saturated() -> bool = tire_joint_saturated;
        tire_suspension_impulse() -> f32 = tire_joint_suspension_impulse;
        tire_stop_impulse() -> f32 = tire_joint_stop_impulse;
        tire_lateral_impulse() -> f32 = tire_joint_lateral_impulse;
        tire_rolling_impulse() -> f32 = tire_joint_rolling_impulse;
        motor_linear_velocity() -> Vec3 = motor_joint_linear_velocity;
        motor_angular_velocity() -> Vec3 = motor_joint_angular_velocity;
        motor_max_velocity_force() -> f32 = motor_joint_max_velocity_force;
        motor_max_velocity_torque() -> f32 = motor_joint_max_velocity_torque;
        motor_linear_hertz() -> f32 = motor_joint_linear_hertz;
        motor_linear_damping_ratio() -> f32 = motor_joint_linear_damping_ratio;
        motor_angular_hertz() -> f32 = motor_joint_angular_hertz;
        motor_angular_damping_ratio() -> f32 = motor_joint_angular_damping_ratio;
        motor_max_spring_force() -> f32 = motor_joint_max_spring_force;
        motor_max_spring_torque() -> f32 = motor_joint_max_spring_torque;
        parallel_spring_hertz() -> f32 = parallel_joint_spring_hertz;
        parallel_spring_damping_ratio() -> f32 = parallel_joint_spring_damping_ratio;
        parallel_max_torque() -> f32 = parallel_joint_max_torque;
        prismatic_spring_enabled() -> bool = prismatic_joint_spring_enabled;
        prismatic_spring_hertz() -> f32 = prismatic_joint_spring_hertz;
        prismatic_spring_damping_ratio() -> f32 = prismatic_joint_spring_damping_ratio;
        prismatic_target_translation() -> f32 = prismatic_joint_target_translation;
        prismatic_limit_enabled() -> bool = prismatic_joint_limit_enabled;
        prismatic_lower_limit() -> f32 = prismatic_joint_lower_limit;
        prismatic_upper_limit() -> f32 = prismatic_joint_upper_limit;
        prismatic_motor_enabled() -> bool = prismatic_joint_motor_enabled;
        prismatic_motor_speed() -> f32 = prismatic_joint_motor_speed;
        prismatic_max_motor_force() -> f32 = prismatic_joint_max_motor_force;
        prismatic_motor_force() -> f32 = prismatic_joint_motor_force;
        prismatic_translation() -> f32 = prismatic_joint_translation;
        prismatic_speed() -> f32 = prismatic_joint_speed;
        revolute_spring_enabled() -> bool = revolute_joint_spring_enabled;
        revolute_joint_max_spring_torque() -> f32 = revolute_joint_max_spring_torque;
        revolute_max_spring_torque() -> f32 = revolute_joint_max_spring_torque;
        revolute_spring_hertz() -> f32 = revolute_joint_spring_hertz;
        revolute_spring_damping_ratio() -> f32 = revolute_joint_spring_damping_ratio;
        revolute_target_angle() -> f32 = revolute_joint_target_angle;
        revolute_angle() -> f32 = revolute_joint_angle;
        revolute_limit_enabled() -> bool = revolute_joint_limit_enabled;
        revolute_lower_limit() -> f32 = revolute_joint_lower_limit;
        revolute_upper_limit() -> f32 = revolute_joint_upper_limit;
        revolute_motor_enabled() -> bool = revolute_joint_motor_enabled;
        revolute_motor_speed() -> f32 = revolute_joint_motor_speed;
        revolute_motor_torque() -> f32 = revolute_joint_motor_torque;
        revolute_max_motor_torque() -> f32 = revolute_joint_max_motor_torque;
        spherical_cone_limit_enabled() -> bool = spherical_joint_cone_limit_enabled;
        spherical_cone_limit() -> f32 = spherical_joint_cone_limit;
        spherical_cone_angle() -> f32 = spherical_joint_cone_angle;
        spherical_twist_limit_enabled() -> bool = spherical_joint_twist_limit_enabled;
        spherical_lower_twist_limit() -> f32 = spherical_joint_lower_twist_limit;
        spherical_upper_twist_limit() -> f32 = spherical_joint_upper_twist_limit;
        spherical_twist_angle() -> f32 = spherical_joint_twist_angle;
        spherical_spring_enabled() -> bool = spherical_joint_spring_enabled;
        spherical_spring_hertz() -> f32 = spherical_joint_spring_hertz;
        spherical_spring_damping_ratio() -> f32 = spherical_joint_spring_damping_ratio;
        spherical_target_rotation() -> Quat = spherical_joint_target_rotation;
        spherical_motor_enabled() -> bool = spherical_joint_motor_enabled;
        spherical_motor_velocity() -> Vec3 = spherical_joint_motor_velocity;
        spherical_motor_torque() -> Vec3 = spherical_joint_motor_torque;
        spherical_max_motor_torque() -> f32 = spherical_joint_max_motor_torque;
        weld_linear_hertz() -> f32 = weld_joint_linear_hertz;
        weld_linear_damping_ratio() -> f32 = weld_joint_linear_damping_ratio;
        weld_angular_hertz() -> f32 = weld_joint_angular_hertz;
        weld_angular_damping_ratio() -> f32 = weld_joint_angular_damping_ratio;
        wheel_suspension_enabled() -> bool = wheel_joint_suspension_enabled;
        wheel_suspension_hertz() -> f32 = wheel_joint_suspension_hertz;
        wheel_suspension_damping_ratio() -> f32 = wheel_joint_suspension_damping_ratio;
        wheel_suspension_limit_enabled() -> bool = wheel_joint_suspension_limit_enabled;
        wheel_lower_suspension_limit() -> f32 = wheel_joint_lower_suspension_limit;
        wheel_upper_suspension_limit() -> f32 = wheel_joint_upper_suspension_limit;
        wheel_spin_motor_enabled() -> bool = wheel_joint_spin_motor_enabled;
        wheel_spin_motor_speed() -> f32 = wheel_joint_spin_motor_speed;
        wheel_max_spin_torque() -> f32 = wheel_joint_max_spin_torque;
        wheel_spin_speed() -> f32 = wheel_joint_spin_speed;
        wheel_spin_torque() -> f32 = wheel_joint_spin_torque;
        wheel_steering_enabled() -> bool = wheel_joint_steering_enabled;
        wheel_steering_hertz() -> f32 = wheel_joint_steering_hertz;
        wheel_steering_damping_ratio() -> f32 = wheel_joint_steering_damping_ratio;
        wheel_max_steering_torque() -> f32 = wheel_joint_max_steering_torque;
        wheel_steering_limit_enabled() -> bool = wheel_joint_steering_limit_enabled;
        wheel_lower_steering_limit() -> f32 = wheel_joint_lower_steering_limit;
        wheel_upper_steering_limit() -> f32 = wheel_joint_upper_steering_limit;
        wheel_target_steering_angle() -> f32 = wheel_joint_target_steering_angle;
        wheel_steering_angle() -> f32 = wheel_joint_steering_angle;
        wheel_steering_torque() -> f32 = wheel_joint_steering_torque;
        kind() -> JointType = joint_type;
        body_a() -> BodyId = joint_body_a;
        body_b() -> BodyId = joint_body_b;
        local_frame_a() -> Transform = joint_local_frame_a;
        local_frame_b() -> Transform = joint_local_frame_b;
        collide_connected() -> bool = joint_collide_connected;
        constraint_force() -> Vec3 = joint_constraint_force;
        constraint_torque() -> Vec3 = joint_constraint_torque;
        linear_separation() -> f32 = joint_linear_separation;
        angular_separation() -> f32 = joint_angular_separation;
        constraint_tuning() -> JointTuning = joint_constraint_tuning;
        force_threshold() -> f32 = joint_force_threshold;
        torque_threshold() -> f32 = joint_torque_threshold;
    }
    write {
        set_distance_length(length: f32) -> () = set_distance_joint_length;
        enable_distance_spring(enabled: bool) -> () = enable_distance_joint_spring;
        set_distance_spring_force_range(lower: f32, upper: f32) -> () = set_distance_joint_spring_force_range;
        set_distance_spring_hertz(hertz: f32) -> () = set_distance_joint_spring_hertz;
        set_distance_spring_damping_ratio(damping_ratio: f32) -> () = set_distance_joint_spring_damping_ratio;
        enable_distance_limit(enabled: bool) -> () = enable_distance_joint_limit;
        set_distance_length_range(min: f32, max: f32) -> () = set_distance_joint_length_range;
        enable_distance_motor(enabled: bool) -> () = enable_distance_joint_motor;
        set_distance_motor_speed(speed: f32) -> () = set_distance_joint_motor_speed;
        set_distance_max_motor_force(force: f32) -> () = set_distance_joint_max_motor_force;
        enable_motion_lock_linear_lock(axis: Axis, enabled: bool) -> () = enable_motion_lock_joint_linear_lock;
        set_tire_contact(local_point_a: impl Into<Vec3>, normal: impl Into<Vec3>) -> () = set_tire_joint_contact;
        /// The angular lock constrains joint frame A's X and Y axes and leaves Z rotation free.
        enable_motion_lock_angular_lock(value: bool) -> () = enable_motion_lock_joint_angular_lock;
        set_mover_linear_velocity(value: impl Into<Vec3>) -> () = set_mover_joint_linear_velocity;
        set_mover_max_velocity_force(value: f32) -> () = set_mover_joint_max_velocity_force;
        set_pogo_rest_length(value: f32) -> () = set_pogo_joint_rest_length;
        set_pogo_spring_hertz(value: f32) -> () = set_pogo_joint_spring_hertz;
        set_pogo_spring_damping_ratio(value: f32) -> () = set_pogo_joint_spring_damping_ratio;
        set_pogo_max_tension_force(value: f32) -> () = set_pogo_joint_max_tension_force;
        set_pogo_max_compression_force(value: f32) -> () = set_pogo_joint_max_compression_force;
        set_pogo_normal(value: impl Into<Vec3>) -> () = set_pogo_joint_normal;
        set_tire_brake_force(value: f32) -> () = set_tire_joint_brake_force;
        set_motor_linear_velocity(velocity: impl Into<Vec3>) -> () = set_motor_joint_linear_velocity;
        set_motor_angular_velocity(velocity: impl Into<Vec3>) -> () = set_motor_joint_angular_velocity;
        set_motor_max_velocity_force(force: f32) -> () = set_motor_joint_max_velocity_force;
        set_motor_max_velocity_torque(torque: f32) -> () = set_motor_joint_max_velocity_torque;
        set_motor_linear_hertz(hertz: f32) -> () = set_motor_joint_linear_hertz;
        set_motor_linear_damping_ratio(damping: f32) -> () = set_motor_joint_linear_damping_ratio;
        set_motor_angular_hertz(hertz: f32) -> () = set_motor_joint_angular_hertz;
        set_motor_angular_damping_ratio(damping: f32) -> () = set_motor_joint_angular_damping_ratio;
        set_motor_max_spring_force(force: f32) -> () = set_motor_joint_max_spring_force;
        set_motor_max_spring_torque(torque: f32) -> () = set_motor_joint_max_spring_torque;
        set_parallel_spring_hertz(hertz: f32) -> () = set_parallel_joint_spring_hertz;
        set_parallel_spring_damping_ratio(damping_ratio: f32) -> () = set_parallel_joint_spring_damping_ratio;
        set_parallel_max_torque(torque: f32) -> () = set_parallel_joint_max_torque;
        enable_prismatic_spring(enabled: bool) -> () = enable_prismatic_joint_spring;
        set_prismatic_spring_hertz(hertz: f32) -> () = set_prismatic_joint_spring_hertz;
        set_prismatic_spring_damping_ratio(damping_ratio: f32) -> () = set_prismatic_joint_spring_damping_ratio;
        set_prismatic_target_translation(target: f32) -> () = set_prismatic_joint_target_translation;
        enable_prismatic_limit(enabled: bool) -> () = enable_prismatic_joint_limit;
        set_prismatic_limits(lower: f32, upper: f32) -> () = set_prismatic_joint_limits;
        enable_prismatic_motor(enabled: bool) -> () = enable_prismatic_joint_motor;
        set_prismatic_motor_speed(speed: f32) -> () = set_prismatic_joint_motor_speed;
        set_prismatic_max_motor_force(force: f32) -> () = set_prismatic_joint_max_motor_force;
        enable_revolute_spring(enabled: bool) -> () = enable_revolute_joint_spring;
        set_revolute_joint_max_spring_torque(torque: f32) -> () = set_revolute_joint_max_spring_torque;
        set_revolute_max_spring_torque(torque: f32) -> () = set_revolute_joint_max_spring_torque;
        set_revolute_spring_hertz(hertz: f32) -> () = set_revolute_joint_spring_hertz;
        set_revolute_spring_damping_ratio(damping_ratio: f32) -> () = set_revolute_joint_spring_damping_ratio;
        set_revolute_target_angle(target: f32) -> () = set_revolute_joint_target_angle;
        enable_revolute_limit(enabled: bool) -> () = enable_revolute_joint_limit;
        set_revolute_limits(lower: f32, upper: f32) -> () = set_revolute_joint_limits;
        enable_revolute_motor(enabled: bool) -> () = enable_revolute_joint_motor;
        set_revolute_motor_speed(speed: f32) -> () = set_revolute_joint_motor_speed;
        set_revolute_max_motor_torque(torque: f32) -> () = set_revolute_joint_max_motor_torque;
        enable_spherical_cone_limit(enabled: bool) -> () = enable_spherical_joint_cone_limit;
        set_spherical_cone_limit(angle: f32) -> () = set_spherical_joint_cone_limit;
        enable_spherical_twist_limit(enabled: bool) -> () = enable_spherical_joint_twist_limit;
        set_spherical_twist_limits(lower: f32, upper: f32) -> () = set_spherical_joint_twist_limits;
        enable_spherical_spring(enabled: bool) -> () = enable_spherical_joint_spring;
        set_spherical_spring_hertz(hertz: f32) -> () = set_spherical_joint_spring_hertz;
        set_spherical_spring_damping_ratio(damping_ratio: f32) -> () = set_spherical_joint_spring_damping_ratio;
        set_spherical_target_rotation(rotation: Quat) -> () = set_spherical_joint_target_rotation;
        enable_spherical_motor(enabled: bool) -> () = enable_spherical_joint_motor;
        set_spherical_motor_velocity(velocity: impl Into<Vec3>) -> () = set_spherical_joint_motor_velocity;
        set_spherical_max_motor_torque(torque: f32) -> () = set_spherical_joint_max_motor_torque;
        set_weld_linear_hertz(hertz: f32) -> () = set_weld_joint_linear_hertz;
        set_weld_linear_damping_ratio(damping_ratio: f32) -> () = set_weld_joint_linear_damping_ratio;
        set_weld_angular_hertz(hertz: f32) -> () = set_weld_joint_angular_hertz;
        set_weld_angular_damping_ratio(damping_ratio: f32) -> () = set_weld_joint_angular_damping_ratio;
        enable_wheel_suspension(enabled: bool) -> () = enable_wheel_joint_suspension;
        set_wheel_suspension_hertz(hertz: f32) -> () = set_wheel_joint_suspension_hertz;
        set_wheel_suspension_damping_ratio(damping_ratio: f32) -> () = set_wheel_joint_suspension_damping_ratio;
        enable_wheel_suspension_limit(enabled: bool) -> () = enable_wheel_joint_suspension_limit;
        set_wheel_suspension_limits(lower: f32, upper: f32) -> () = set_wheel_joint_suspension_limits;
        enable_wheel_spin_motor(enabled: bool) -> () = enable_wheel_joint_spin_motor;
        set_wheel_spin_motor_speed(speed: f32) -> () = set_wheel_joint_spin_motor_speed;
        set_wheel_max_spin_torque(torque: f32) -> () = set_wheel_joint_max_spin_torque;
        enable_wheel_steering(enabled: bool) -> () = enable_wheel_joint_steering;
        set_wheel_steering_hertz(hertz: f32) -> () = set_wheel_joint_steering_hertz;
        set_wheel_steering_damping_ratio(damping_ratio: f32) -> () = set_wheel_joint_steering_damping_ratio;
        set_wheel_max_steering_torque(torque: f32) -> () = set_wheel_joint_max_steering_torque;
        enable_wheel_steering_limit(enabled: bool) -> () = enable_wheel_joint_steering_limit;
        set_wheel_steering_limits(lower: f32, upper: f32) -> () = set_wheel_joint_steering_limits;
        set_wheel_target_steering_angle(radians: f32) -> () = set_wheel_joint_target_steering_angle;
        set_local_frame_a(frame: Transform) -> () = set_joint_local_frame_a;
        set_local_frame_b(frame: Transform) -> () = set_joint_local_frame_b;
        set_collide_connected(collide: bool) -> () = set_joint_collide_connected;
        wake_bodies() -> () = wake_joint_bodies;
        set_constraint_tuning(tuning: JointTuning) -> () = set_joint_constraint_tuning;
        set_force_threshold(threshold: f32) -> () = set_joint_force_threshold;
        set_torque_threshold(threshold: f32) -> () = set_joint_torque_threshold;
    }
}
