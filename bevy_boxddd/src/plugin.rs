//! Bevy plugin wiring for `boxddd` fixed-step physics.

use crate::debug_draw::{
    BoxdddDebugDrawFrame, BoxdddDebugDrawSettings, collect_debug_draw_commands,
};
use crate::messages::{
    BoxdddBodyMoveMessage, BoxdddContactBeginMessage, BoxdddContactEndMessage,
    BoxdddContactHitMessage, BoxdddErrorMessage, BoxdddOperation, BoxdddSensorBeginMessage,
    BoxdddSensorEndMessage,
};
use crate::resources::{BoxdddErrorPolicy, BoxdddPhysicsContext, BoxdddPhysicsSettings};
use crate::systems::{
    PendingShapeRebuilds, apply_body_controls, apply_body_settings, apply_body_types,
    cleanup_removed_bodies, cleanup_removed_colliders, cleanup_removed_joints,
    create_missing_bodies, create_missing_joints, create_missing_shapes, discard_body,
    discard_joint, discard_shape, publish_physics_messages, queue_body, queue_joint, queue_shape,
    queue_shape_rebuild, reconcile_stale_handles, report_step_error, step_world,
    sync_bevy_transforms_to_boxddd, sync_boxddd_transforms_to_bevy,
};
use bevy_app::{App, FixedUpdate, Plugin};
use bevy_ecs::schedule::{IntoScheduleConfigs, SystemSet};
use bevy_time::{Fixed, Time};
use boxddd::{Foundation, FoundationConfig};
use std::time::Duration;

/// Ordered phases of [`FixedUpdate`]. New native handles are visible after
/// [`Self::Reconcile`]. Write control components before [`Self::Inputs`] or
/// apply native inputs directly between [`Self::Inputs`] and [`Self::Step`].
///
/// ```
/// use bevy_app::{App, FixedUpdate};
/// use bevy_boxddd::prelude::*;
/// use bevy_ecs::prelude::*;
/// use bevy_math::Vec3;
///
/// fn launch(mut commands: Commands, bodies: Query<Entity, Added<BoxdddBody>>) {
///     for entity in &bodies {
///         commands.entity(entity).insert(ExternalImpulse::at_center(Vec3::Y));
///     }
/// }
///
/// App::new()
///     .add_plugins(BoxdddPhysicsPlugin::new(FoundationConfig::default()))
///     .add_systems(FixedUpdate, launch
///         .after(BoxdddPhysicsSet::Reconcile)
///         .before(BoxdddPhysicsSet::Inputs));
/// ```
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoxdddPhysicsSet {
    /// Retire removed objects and reconcile bodies, settings, shapes and joints.
    Reconcile,
    /// Apply forces, velocities, impulses and Bevy-authored transforms.
    Inputs,
    /// Advance the native world.
    Step,
    /// Publish messages from the advanced step.
    Events,
    /// Write physics-authored transforms back to Bevy.
    Transforms,
    /// Collect debug assets and draw commands when enabled.
    DebugDraw,
    /// Report step errors after publishing any advanced state.
    ReportErrors,
}

/// Plugin that owns the Box3D world and registers fixed-step physics systems.
#[derive(Clone, Debug)]
pub struct BoxdddPhysicsPlugin {
    foundation_config: FoundationConfig,
    settings: BoxdddPhysicsSettings,
}

impl BoxdddPhysicsPlugin {
    /// Creates the plugin with explicit process-wide Foundation configuration and default
    /// per-App physics settings.
    pub fn new(foundation_config: FoundationConfig) -> Self {
        Self {
            foundation_config,
            settings: BoxdddPhysicsSettings::default(),
        }
    }

    /// Replaces the per-App physics settings.
    #[must_use]
    pub fn with_settings(mut self, settings: BoxdddPhysicsSettings) -> Self {
        self.settings = settings;
        self
    }

    /// Returns the immutable Foundation configuration this plugin requests.
    pub const fn foundation_config(&self) -> FoundationConfig {
        self.foundation_config
    }
}

impl Plugin for BoxdddPhysicsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<BoxdddErrorMessage>()
            .add_message::<BoxdddBodyMoveMessage>()
            .add_message::<BoxdddContactBeginMessage>()
            .add_message::<BoxdddContactEndMessage>()
            .add_message::<BoxdddContactHitMessage>()
            .add_message::<BoxdddSensorBeginMessage>()
            .add_message::<BoxdddSensorEndMessage>();

        app.insert_resource(self.settings.clone());
        app.init_resource::<BoxdddDebugDrawSettings>()
            .init_resource::<BoxdddDebugDrawFrame>();

        if let Some(seconds) = self.settings.fixed_timestep_seconds {
            if let Ok(duration) = Duration::try_from_secs_f64(seconds)
                && !duration.is_zero()
            {
                app.insert_resource(Time::<Fixed>::from_duration(duration));
            } else {
                let message = BoxdddErrorMessage {
                    operation: BoxdddOperation::ConfigureFixedTimestep,
                    entity: None,
                    error: invalid_fixed_timestep_error(seconds),
                };
                report_startup_error(app, self.settings.error_policy, message);
                app.insert_resource(Time::<Fixed>::default());
            }
        }

        let context = match Foundation::initialize(self.foundation_config) {
            Ok(foundation) => match BoxdddPhysicsContext::new(foundation, &self.settings) {
                Ok(context) => context,
                Err(error) => {
                    let message = BoxdddErrorMessage {
                        operation: BoxdddOperation::CreateWorld,
                        entity: None,
                        error,
                    };
                    report_startup_error(app, self.settings.error_policy, message);
                    BoxdddPhysicsContext::disabled()
                }
            },
            Err(error) => {
                let message = BoxdddErrorMessage {
                    operation: BoxdddOperation::InitializeFoundation,
                    entity: None,
                    error,
                };
                report_startup_error(app, self.settings.error_policy, message);
                BoxdddPhysicsContext::disabled()
            }
        };

        use BoxdddPhysicsSet::*;
        app.insert_non_send(context)
            .init_resource::<PendingShapeRebuilds>()
            .add_observer(discard_body)
            .add_observer(discard_shape)
            .add_observer(discard_joint)
            .add_observer(queue_body)
            .add_observer(queue_shape)
            .add_observer(queue_shape_rebuild)
            .add_observer(queue_joint)
            .configure_sets(
                FixedUpdate,
                (
                    Reconcile,
                    Inputs,
                    Step,
                    Events,
                    Transforms,
                    DebugDraw,
                    ReportErrors,
                )
                    .chain(),
            )
            .add_systems(
                FixedUpdate,
                (
                    (
                        reconcile_stale_handles,
                        cleanup_removed_bodies,
                        create_missing_bodies,
                        apply_body_settings,
                        cleanup_removed_colliders,
                        cleanup_removed_joints,
                        // Detach static-only shapes before new or retried type changes.
                        apply_body_types,
                        create_missing_shapes,
                        create_missing_joints,
                    )
                        .chain()
                        .in_set(Reconcile),
                    (apply_body_controls, sync_bevy_transforms_to_boxddd)
                        .chain()
                        .in_set(Inputs),
                    step_world.in_set(Step),
                    publish_physics_messages.in_set(Events),
                    sync_boxddd_transforms_to_bevy.in_set(Transforms),
                    collect_debug_draw_commands.in_set(DebugDraw),
                    report_step_error.in_set(ReportErrors),
                ),
            );
    }
}

fn report_startup_error(app: &mut App, policy: BoxdddErrorPolicy, message: BoxdddErrorMessage) {
    if policy == BoxdddErrorPolicy::MessageAndLog {
        log::error!("{message:?}");
    }
    app.world_mut().write_message(message);
}

fn invalid_fixed_timestep_error(seconds: f64) -> boxddd::Error {
    let reason = if seconds.is_finite() {
        boxddd::error::InvalidValueReason::OutOfRange
    } else {
        boxddd::error::InvalidValueReason::NonFinite
    };
    boxddd::Error::InvalidValue {
        context: "physics.fixed_timestep_seconds",
        reason,
    }
}
