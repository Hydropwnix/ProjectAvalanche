pub mod camera;
pub mod frame_task;
pub mod level_scope;
pub mod load_pool;
pub mod model_view;
pub mod render_setup;
pub mod ride_shared;
pub mod world_bridge;

pub use camera::{GAME_ASPECT, GAME_FAR, GAME_NEAR, GAME_REST_HFOV_DEG, GameProjection};
pub use level_scope::{LevelPostStartup, LevelPreStartup, LevelResources, LevelStartup, scoped};
pub use model_view::{GameCamera3d, GameViewTargets, ModelViewCamera};
pub use render_setup::{render_backends, render_plugin};
pub use ride_shared::{
    CasterContact, GameTime, RideBotsPending, RideRenderState, RideStepSet, RiderRoot, SnowContact, TerrainRipple,
    WRAP_NS, blend_rotation, ground_orientation, interpolate, register_time, step_ns, trajectory_rotation,
    view_seconds, viewer_event_choice,
};
pub use world_bridge::{
    CAMERA_TYPE_15P, CAMERA_TYPE_FAR, CAMERA_TYPE_NORMAL, CAMERA_TYPE_REVERSE, CAMERA_TYPE_TUTORIAL, CameraTypeLink,
    ChaseView, FIXED_FRAME, FixedShotClock, HudText, LevelEntity, PipelinesReady, ScriptPad, SessionRoot,
    ShellLevelActive, TestGear, ViewerCamera, ViewerControls, ViewerRide, alt_held,
};
