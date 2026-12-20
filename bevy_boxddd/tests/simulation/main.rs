mod joints;
mod messages;
mod ownership;
mod query;
mod transform_sync;

use bevy_app::App;
use bevy_boxddd::prelude::*;
use bevy_time::{TimePlugin, TimeUpdateStrategy};

fn physics_app(settings: BoxdddPhysicsSettings) -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin)
        .insert_resource(TimeUpdateStrategy::FixedTimesteps(1))
        .add_plugins(
            BoxdddPhysicsPlugin::new(boxddd::FoundationConfig::default()).with_settings(settings),
        );
    app
}

fn run_fixed_frames(app: &mut App, count: usize) {
    for _ in 0..count {
        app.update();
    }
}

fn physics_world(app: &App) -> &boxddd::World {
    app.world()
        .get_non_send::<BoxdddPhysicsContext>()
        .and_then(BoxdddPhysicsContext::world)
        .expect("physics world should be initialized")
}
