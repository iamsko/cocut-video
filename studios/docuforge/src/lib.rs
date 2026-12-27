//! CoCut DocuForge — 10-in-1 documentary, investigative reconstruction,
//! cinema data, photo parallax, 2D puppet rig, infinite zoom, history timeline,
//! X-ray cutaway, real motion physics, and documentary story director studio.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unimplemented,
        clippy::todo,
        clippy::unreachable
    )
)]

pub mod cinema_data;
pub mod commands;
pub mod crime_scene_3d;
pub mod evidence_desk;
pub mod history_timeline;
pub mod infinite_zoom;
mod math;
pub mod motion_physics;
pub mod photo_parallax;
pub mod puppet_rig_2d;
pub mod story_director;
pub mod ui;
pub mod xray_exploded;

pub use cinema_data::{
    ChartKind, ChartSeries, CinemaDataScene, ConnectionEdge, ConnectionNode, ScaleStackSpec,
    compute_scale_stacks, evaluate_connection_web, format_money_counter,
};
pub use commands::{
    DocuForgeSession, DocuSubStudio, execute_studio_command, list_studio_commands,
    render_preview_rgba,
};
pub use crime_scene_3d::{
    CameraHermiteKey, CctvOverlaySpec, CrimeScene3d, Mannequin3d, RoomArchitecture, RoomKind,
    SightlineCone, evaluate_camera_hermite, fresnel_rim_intensity,
};
pub use evidence_desk::{
    DocumentCard, EvidenceDeskScene, HighlightStroke, MagnifierLens, PinboardLink,
    solve_catenary_points, spotlight_falloff,
};
pub use history_timeline::{
    EraEvent, HistoryTimelineScene, OdometerDigit, ScrollSample, compute_odometer_digits,
    ink_stamp_impact, typewriter_reveal_count,
};
pub use infinite_zoom::{
    FloatingOriginCamera, InfiniteZoomScene, OctaveLayer, OctaveSample, evaluate_octave_weights,
};
pub use math::{Vec2, Vec3};
pub use motion_physics::{
    CatenaryCable, DominoBlock, DominoChain, FlowRibbonSample, MotionPhysicsScene, RigidBody,
};
pub use photo_parallax::{
    AtmosphereKind, AtmosphereParticle, ParallaxCameraPush, PhotoParallaxScene,
    generate_atmosphere_particles, slice_rgba_depth_planes,
};
pub use puppet_rig_2d::{
    BoneNode, HeadPoseInput, HeadPoseRig, PuppetRigScene, SecondaryPendulum, Viseme, VisemeKey,
    audio_pcm_to_visemes, solve_fabrik_2d, solve_two_bone_ik,
};
pub use story_director::{
    ChapterTitleCard, SourceCitation, StoryBeat, StoryDirectorScene, StoryPhase,
    tension_audio_envelope,
};
pub use ui::show_docuforge_studio;
pub use xray_exploded::{
    CutawayPlane, ExplodedPart, LeaderLabelLayout, XrayExplodedScene, layout_leader_labels,
};
