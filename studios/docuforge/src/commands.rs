//! JSON command API, session container, and Obsidian RGBA preview renderer
//! for CoCut DocuForge (all 10 sub-studios, 34 commands).

use cocut_mods::{command_descriptor_json, encode_base64};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::cinema_data::{
    ChartKind, CinemaDataScene, ConnectionEdge, ConnectionNode, compute_scale_stacks,
    evaluate_connection_web, format_money_counter,
};
use crate::crime_scene_3d::{
    CameraHermiteKey, CrimeScene3d, Mannequin3d, RoomKind, SightlineCone,
};
use crate::evidence_desk::{DocumentCard, EvidenceDeskScene, HighlightStroke};
use crate::history_timeline::{EraEvent, HistoryTimelineScene};
use crate::infinite_zoom::{InfiniteZoomScene, OctaveLayer};
use crate::math::{OBSIDIAN_BG, PreviewCanvas, Vec2, Vec3, clamp_finite, finite_or};
use crate::motion_physics::{MotionPhysicsScene, RigidBody};
use crate::photo_parallax::{
    AtmosphereKind, PhotoParallaxScene, generate_atmosphere_particles, slice_rgba_depth_planes,
};
use crate::puppet_rig_2d::{
    BoneNode, HeadPoseInput, PuppetRigScene, audio_pcm_to_visemes, solve_fabrik_2d,
};
use crate::story_director::{SourceCitation, StoryDirectorScene, tension_audio_envelope};
use crate::xray_exploded::{ExplodedPart, XrayExplodedScene};

/// Active sub-studio inside CoCut DocuForge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocuSubStudio {
    #[default]
    CrimeScene3d,
    EvidenceDesk,
    CinemaData,
    PhotoParallax,
    PuppetRig2d,
    InfiniteZoom,
    HistoryTimeline,
    XrayExploded,
    MotionPhysics,
    StoryDirector,
}

impl DocuSubStudio {
    pub const ALL: [Self; 10] = [
        Self::CrimeScene3d,
        Self::EvidenceDesk,
        Self::CinemaData,
        Self::PhotoParallax,
        Self::PuppetRig2d,
        Self::InfiniteZoom,
        Self::HistoryTimeline,
        Self::XrayExploded,
        Self::MotionPhysics,
        Self::StoryDirector,
    ];

    pub const fn slug(self) -> &'static str {
        match self {
            Self::CrimeScene3d => "crime_scene_3d",
            Self::EvidenceDesk => "evidence_desk",
            Self::CinemaData => "cinema_data",
            Self::PhotoParallax => "photo_parallax",
            Self::PuppetRig2d => "puppet_rig_2d",
            Self::InfiniteZoom => "infinite_zoom",
            Self::HistoryTimeline => "history_timeline",
            Self::XrayExploded => "xray_exploded",
            Self::MotionPhysics => "motion_physics",
            Self::StoryDirector => "story_director",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::CrimeScene3d => "3D Crime Scene",
            Self::EvidenceDesk => "Evidence Desk",
            Self::CinemaData => "Cinema Data",
            Self::PhotoParallax => "Photo Parallax",
            Self::PuppetRig2d => "2D Puppet Rig",
            Self::InfiniteZoom => "Infinite Zoom",
            Self::HistoryTimeline => "History Timeline",
            Self::XrayExploded => "X-Ray Exploded",
            Self::MotionPhysics => "Motion Physics",
            Self::StoryDirector => "Story Director",
        }
    }

    fn parse(raw: &str) -> Result<Self, String> {
        let key = raw.trim().to_ascii_lowercase().replace('-', "_");
        for s in Self::ALL {
            if s.slug() == key || s.slug().replace('_', "") == key {
                return Ok(s);
            }
        }
        Err(format!("unknown DocuForge sub-studio: `{raw}`"))
    }
}

/// Persistent DocuForge document + transient caches (`0 MB RAM` when idle).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DocuForgeSession {
    pub active_studio: DocuSubStudio,
    pub crime3d: CrimeScene3d,
    pub evidence: EvidenceDeskScene,
    pub data: CinemaDataScene,
    pub parallax: PhotoParallaxScene,
    pub puppet: PuppetRigScene,
    pub zoom: InfiniteZoomScene,
    pub history: HistoryTimelineScene,
    pub xray: XrayExplodedScene,
    pub physics: MotionPhysicsScene,
    pub story: StoryDirectorScene,
    #[serde(skip)]
    pub last_frame: Vec<u8>,
}

impl DocuForgeSession {
    /// Free all cached RGBA and scratch buffers so idle footprint returns to minimal state.
    pub fn trim_caches(&mut self) {
        self.last_frame.clear();
        self.last_frame.shrink_to_fit();
        self.parallax.trim_caches();
    }
}

/// Return the JSON descriptor catalog for all 34 DocuForge commands.
pub fn list_studio_commands() -> Value {
    json!({
        "commands": [
            command_descriptor_json("docu.listStudios", "List DocuForge Sub-Studios", "", false),
            command_descriptor_json("docu.selectStudio", "Select Active Sub-Studio", "studio", true),
            command_descriptor_json("docu.crime3d.buildRoom", "Build 3D Dark-Glass Room", "kind?, label?, width_m?, depth_m?, height_m?, glass_opacity?", true),
            command_descriptor_json("docu.crime3d.addMannequin", "Add Fresnel Mannequin", "id?, position?, yaw_deg?, height_m?, pose?, fresnel_power?", true),
            command_descriptor_json("docu.crime3d.addSightline", "Add Laser Sightline Cone", "id?, origin, target, half_angle_deg?", true),
            command_descriptor_json("docu.crime3d.setCameraPath", "Set Hermite Camera Path", "keyframes, time_s?", true),
            command_descriptor_json("docu.evidence.placeDocument", "Place Evidence Card", "id?, title?, excerpt?, center?, size?, rotation_deg?, pinned?", true),
            command_descriptor_json("docu.evidence.addHighlight", "Add Highlighter Stroke", "doc_id?, start, end, width?, start_time_s?, duration_s?", true),
            command_descriptor_json("docu.evidence.setMagnifier", "Configure Magnifier Lens", "enabled?, center?, radius?, zoom?", true),
            command_descriptor_json("docu.evidence.linkPinboard", "Link Pinboard Catenary String", "from_doc, to_doc, sag?", true),
            command_descriptor_json("docu.data.buildChart", "Build Animated Chart", "title?, kind?, labels?, values?, reveal_t?", true),
            command_descriptor_json("docu.data.moneyCounter", "Format Ticking Money Counter", "target, progress?, prefix?", false),
            command_descriptor_json("docu.data.scaleStack3d", "Compute 3D Scale Stacks", "items, unit_value?", true),
            command_descriptor_json("docu.data.connectionWeb", "Relax Force-Directed Node Web", "nodes, edges?, iterations?, playhead_s?", true),
            command_descriptor_json("docu.parallax.sliceDepth", "Slice Photo Depth Planes", "width?, height?, plane_count?, rgba_len?", true),
            command_descriptor_json("docu.parallax.setAtmosphere", "Set Dust/Smoke/Rain Layer", "kind?, density?, time_s?", true),
            command_descriptor_json("docu.parallax.setCameraPush", "Set 3D Pinhole Dolly/Pan", "dolly?, pan_x?, pan_y?, fov_deg?", true),
            command_descriptor_json("docu.puppet.rigBones", "Rig Bones & Solve IK/FABRIK", "bones?, target?, iterations?", true),
            command_descriptor_json("docu.puppet.syncVoiceover", "Convert PCM to 9-Viseme Track", "samples, sample_rate_hz?, hop_ms?", true),
            command_descriptor_json("docu.puppet.applyHeadPose", "Apply Head-Pose Rig Input", "yaw_deg?, pitch_deg?, roll_deg?, blink?, mouth_open?", true),
            command_descriptor_json("docu.zoom.addOctaveLayer", "Add Infinite-Zoom Octave Layer", "id?, label?, octave, center?", true),
            command_descriptor_json("docu.zoom.evaluateAtOctave", "Evaluate Floating-Origin Octave", "octave", false),
            command_descriptor_json("docu.history.addEraEvent", "Add Timeline Era Event", "year, title?, subtitle?, era_label?, stamp_label?", true),
            command_descriptor_json("docu.history.scrollToYear", "Whip-Pan Scroll to Year", "year, progress?", true),
            command_descriptor_json("docu.xray.setCutawayPlane", "Set Signed Cutaway Plane", "enabled?, normal?, offset?, rim_glow?", true),
            command_descriptor_json("docu.xray.explodeParts", "Solve Exploded Parts", "explode_t, parts?", true),
            command_descriptor_json("docu.physics.addBody", "Add Rigid Body", "id?, position?, velocity?, mass?, radius?, restitution?, friction?", true),
            command_descriptor_json("docu.physics.addCable", "Add Verlet Catenary Cable", "id?, start?, end?, segments?, slack?", true),
            command_descriptor_json("docu.physics.addDominoChain", "Add Domino Chain", "id?, count?, spacing?, impulse?", true),
            command_descriptor_json("docu.physics.stepSimulation", "Step 120Hz Physics Solver", "duration_s?", true),
            command_descriptor_json("docu.story.planTensionArc", "Plan Story Tension Curve", "title?, total_duration_s?", true),
            command_descriptor_json("docu.story.generateChapters", "Generate Chapter Title Cards", "", true),
            command_descriptor_json("docu.story.addCitation", "Add Lower-Left Citation", "id?, source_name?, reference_date?, url_or_archive?, start_s?, end_s?", true),
            command_descriptor_json("docu.renderFrame", "Render Active Sub-Studio RGBA", "width?, height?", false),
        ]
    })
}

/// Dispatch one `docu.*` command against `session`.
pub fn execute_studio_command(
    session: &mut DocuForgeSession,
    command: &str,
    params: Value,
) -> Result<Value, String> {
    if let Some(res) = dispatch_visual_group(session, command, &params) {
        return res;
    }
    if let Some(res) = dispatch_sim_group(session, command, &params) {
        return res;
    }
    Err(format!("unknown DocuForge command: `{command}`"))
}

fn dispatch_visual_group(
    s: &mut DocuForgeSession,
    cmd: &str,
    p: &Value,
) -> Option<Result<Value, String>> {
    match cmd {
        "docu.listStudios" => Some(Ok(cmd_list_studios())),
        "docu.selectStudio" => Some(cmd_select_studio(s, p)),
        "docu.crime3d.buildRoom" => Some(Ok(cmd_crime_build_room(s, p))),
        "docu.crime3d.addMannequin" => Some(Ok(cmd_crime_add_mannequin(s, p))),
        "docu.crime3d.addSightline" => Some(Ok(cmd_crime_add_sightline(s, p))),
        "docu.crime3d.setCameraPath" => Some(Ok(cmd_crime_set_camera(s, p))),
        "docu.evidence.placeDocument" => Some(Ok(cmd_evidence_place_doc(s, p))),
        "docu.evidence.addHighlight" => Some(Ok(cmd_evidence_highlight(s, p))),
        "docu.evidence.setMagnifier" => Some(Ok(cmd_evidence_magnifier(s, p))),
        "docu.evidence.linkPinboard" => Some(Ok(cmd_evidence_link(s, p))),
        "docu.data.buildChart" => Some(Ok(cmd_data_build_chart(s, p))),
        "docu.data.moneyCounter" => Some(Ok(cmd_data_money_counter(s, p))),
        "docu.data.scaleStack3d" => Some(Ok(cmd_data_scale_stack(s, p))),
        "docu.data.connectionWeb" => Some(Ok(cmd_data_connection_web(s, p))),
        "docu.renderFrame" => Some(Ok(cmd_render_frame(s, p))),
        _ => None,
    }
}

fn dispatch_sim_group(
    s: &mut DocuForgeSession,
    cmd: &str,
    p: &Value,
) -> Option<Result<Value, String>> {
    match cmd {
        "docu.parallax.sliceDepth" => Some(Ok(cmd_parallax_slice(s, p))),
        "docu.parallax.setAtmosphere" => Some(Ok(cmd_parallax_atmo(s, p))),
        "docu.parallax.setCameraPush" => Some(Ok(cmd_parallax_camera(s, p))),
        "docu.puppet.rigBones" => Some(Ok(cmd_puppet_rig(s, p))),
        "docu.puppet.syncVoiceover" => Some(Ok(cmd_puppet_voice(s, p))),
        "docu.puppet.applyHeadPose" => Some(Ok(cmd_puppet_head_pose(s, p))),
        "docu.zoom.addOctaveLayer" => Some(Ok(cmd_zoom_add_layer(s, p))),
        "docu.zoom.evaluateAtOctave" => Some(Ok(cmd_zoom_eval(s, p))),
        "docu.history.addEraEvent" => Some(Ok(cmd_history_add(s, p))),
        "docu.history.scrollToYear" => Some(Ok(cmd_history_scroll(s, p))),
        "docu.xray.setCutawayPlane" => Some(Ok(cmd_xray_cutaway(s, p))),
        "docu.xray.explodeParts" => Some(Ok(cmd_xray_explode(s, p))),
        "docu.physics.addBody" => Some(Ok(cmd_physics_add_body(s, p))),
        "docu.physics.addCable" => Some(Ok(cmd_physics_add_cable(s, p))),
        "docu.physics.addDominoChain" => Some(Ok(cmd_physics_add_domino(s, p))),
        "docu.physics.stepSimulation" => Some(Ok(cmd_physics_step(s, p))),
        "docu.story.planTensionArc" => Some(Ok(cmd_story_plan(s, p))),
        "docu.story.generateChapters" => Some(Ok(cmd_story_chapters(s))),
        "docu.story.addCitation" => Some(Ok(cmd_story_citation(s, p))),
        _ => None,
    }
}

/// Render a crisp Obsidian-themed `#0B0D12` RGBA preview of the active sub-studio.
/// Safe for zero dimensions (clamped to sensible defaults).
pub fn render_preview_rgba(
    session: &DocuForgeSession,
    max_width: u32,
    max_height: u32,
) -> (u32, u32, Vec<u8>) {
    let w = if max_width == 0 { 640 } else { max_width.clamp(32, 1920) };
    let h = if max_height == 0 { 360 } else { max_height.clamp(32, 1080) };
    let mut canvas = PreviewCanvas::new(w, h, OBSIDIAN_BG);
    match session.active_studio {
        DocuSubStudio::CrimeScene3d => session.crime3d.render_preview(&mut canvas),
        DocuSubStudio::EvidenceDesk => session.evidence.render_preview(&mut canvas),
        DocuSubStudio::CinemaData => session.data.render_preview(&mut canvas),
        DocuSubStudio::PhotoParallax => session.parallax.render_preview(&mut canvas),
        DocuSubStudio::PuppetRig2d => session.puppet.render_preview(&mut canvas),
        DocuSubStudio::InfiniteZoom => session.zoom.render_preview(&mut canvas),
        DocuSubStudio::HistoryTimeline => session.history.render_preview(&mut canvas),
        DocuSubStudio::XrayExploded => session.xray.render_preview(&mut canvas),
        DocuSubStudio::MotionPhysics => session.physics.render_preview(&mut canvas),
        DocuSubStudio::StoryDirector => session.story.render_preview(&mut canvas),
    }
    canvas.draw_vignette();
    (canvas.width, canvas.height, canvas.pixels)
}

fn read_f64(p: &Value, key: &str, fallback: f64) -> f64 {
    p.get(key).and_then(Value::as_f64).map_or(fallback, |v| finite_or(v, fallback))
}

fn read_str(p: &Value, key: &str, fallback: &str) -> String {
    p.get(key).and_then(Value::as_str).unwrap_or(fallback).to_string()
}

fn read_vec2(p: &Value, key: &str, fallback: Vec2) -> Vec2 {
    match p.get(key) {
        Some(Value::Array(arr)) if arr.len() >= 2 => Vec2::new(
            arr[0].as_f64().unwrap_or(fallback.x),
            arr[1].as_f64().unwrap_or(fallback.y),
        )
        .sanitized(),
        Some(Value::Object(map)) => Vec2::new(
            map.get("x").and_then(Value::as_f64).unwrap_or(fallback.x),
            map.get("y").and_then(Value::as_f64).unwrap_or(fallback.y),
        )
        .sanitized(),
        _ => fallback,
    }
}

fn read_vec3(p: &Value, key: &str, fallback: Vec3) -> Vec3 {
    match p.get(key) {
        Some(Value::Array(arr)) if arr.len() >= 3 => Vec3::new(
            arr[0].as_f64().unwrap_or(fallback.x),
            arr[1].as_f64().unwrap_or(fallback.y),
            arr[2].as_f64().unwrap_or(fallback.z),
        )
        .sanitized(),
        Some(Value::Object(map)) => Vec3::new(
            map.get("x").and_then(Value::as_f64).unwrap_or(fallback.x),
            map.get("y").and_then(Value::as_f64).unwrap_or(fallback.y),
            map.get("z").and_then(Value::as_f64).unwrap_or(fallback.z),
        )
        .sanitized(),
        _ => fallback,
    }
}

fn cmd_list_studios() -> Value {
    let list: Vec<Value> = DocuSubStudio::ALL
        .into_iter()
        .map(|s| json!({ "slug": s.slug(), "label": s.label() }))
        .collect();
    json!({ "studios": list, "count": list.len() })
}

fn cmd_select_studio(s: &mut DocuForgeSession, p: &Value) -> Result<Value, String> {
    let raw = p
        .get("studio")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing `studio` string parameter".to_string())?;
    let studio = DocuSubStudio::parse(raw)?;
    s.active_studio = studio;
    Ok(json!({ "active_studio": studio.slug(), "label": studio.label() }))
}

fn cmd_crime_build_room(s: &mut DocuForgeSession, p: &Value) -> Value {
    let kind = match read_str(p, "kind", "room").to_ascii_lowercase().as_str() {
        "street" => RoomKind::Street,
        "building" => RoomKind::Building,
        "cabin" => RoomKind::Cabin,
        _ => RoomKind::Room,
    };
    s.crime3d.build_room(
        kind,
        read_str(p, "label", "Exhibit Room"),
        read_f64(p, "width_m", 8.0),
        read_f64(p, "depth_m", 10.0),
        read_f64(p, "height_m", 3.4),
        read_f64(p, "glass_opacity", 0.28),
    );
    s.active_studio = DocuSubStudio::CrimeScene3d;
    json!({ "room": s.crime3d.room })
}

fn cmd_crime_add_mannequin(s: &mut DocuForgeSession, p: &Value) -> Value {
    let id = read_str(p, "id", &format!("subject_{}", s.crime3d.mannequins.len() + 1));
    s.crime3d.add_mannequin(Mannequin3d {
        id: id.clone(),
        position: read_vec3(p, "position", Vec3::new(0.0, 0.0, 0.0)),
        yaw_deg: read_f64(p, "yaw_deg", 0.0),
        height_m: read_f64(p, "height_m", 1.78),
        pose: read_str(p, "pose", "standing"),
        rim_color: [0.22, 0.74, 0.97],
        fresnel_power: read_f64(p, "fresnel_power", 2.8),
    });
    json!({ "id": id, "mannequin_count": s.crime3d.mannequins.len() })
}

fn cmd_crime_add_sightline(s: &mut DocuForgeSession, p: &Value) -> Value {
    let id = read_str(p, "id", &format!("sight_{}", s.crime3d.sightlines.len() + 1));
    let cone = SightlineCone::new(
        id.clone(),
        read_vec3(p, "origin", Vec3::new(-2.0, 1.7, 0.0)),
        read_vec3(p, "target", Vec3::new(2.0, 1.2, 0.0)),
        read_f64(p, "half_angle_deg", 6.0),
    );
    let label = cone.readout_label();
    let dist = s.crime3d.add_sightline(cone);
    json!({ "id": id, "distance_m": dist, "readout": label, "count": s.crime3d.sightlines.len() })
}

fn cmd_crime_set_camera(s: &mut DocuForgeSession, p: &Value) -> Value {
    let keys: Vec<CameraHermiteKey> = p
        .get("keyframes")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let time_s = read_f64(p, "time_s", 0.0);
    s.crime3d.set_camera_path(keys);
    s.crime3d.playhead_s = time_s;
    let (pos, tgt, fov) = s.crime3d.sample_camera(time_s);
    json!({ "key_count": s.crime3d.camera_path.len(), "position": pos, "target": tgt, "fov_deg": fov })
}

fn cmd_evidence_place_doc(s: &mut DocuForgeSession, p: &Value) -> Value {
    let id = read_str(p, "id", &format!("doc_{}", s.evidence.documents.len() + 1));
    s.evidence.place_document(DocumentCard {
        id: id.clone(),
        title: read_str(p, "title", "Exhibit Card"),
        excerpt: read_str(p, "excerpt", "Redacted clipping"),
        center: read_vec2(p, "center", Vec2::new(0.0, 0.0)),
        size: read_vec2(p, "size", Vec2::new(0.32, 0.22)),
        rotation_deg: read_f64(p, "rotation_deg", 0.0),
        elevation: read_f64(p, "elevation", 0.02),
        pinned: p.get("pinned").and_then(Value::as_bool).unwrap_or(true),
    });
    s.active_studio = DocuSubStudio::EvidenceDesk;
    json!({ "id": id, "document_count": s.evidence.documents.len() })
}

fn cmd_evidence_highlight(s: &mut DocuForgeSession, p: &Value) -> Value {
    let stroke = HighlightStroke {
        doc_id: read_str(p, "doc_id", "doc_1"),
        start: read_vec2(p, "start", Vec2::new(-0.15, 0.0)),
        end: read_vec2(p, "end", Vec2::new(0.15, 0.0)),
        width: read_f64(p, "width", 0.025),
        color: [0.96, 0.62, 0.04, 0.65],
        start_time_s: read_f64(p, "start_time_s", 0.0),
        duration_s: read_f64(p, "duration_s", 0.8),
    };
    s.evidence.add_highlight(stroke);
    json!({ "highlight_count": s.evidence.highlights.len() })
}

fn cmd_evidence_magnifier(s: &mut DocuForgeSession, p: &Value) -> Value {
    s.evidence.set_magnifier(
        p.get("enabled").and_then(Value::as_bool).unwrap_or(true),
        read_vec2(p, "center", Vec2::new(0.0, 0.0)),
        read_f64(p, "radius", 0.16),
        read_f64(p, "zoom", 2.25),
    );
    json!({ "magnifier": s.evidence.magnifier })
}

fn cmd_evidence_link(s: &mut DocuForgeSession, p: &Value) -> Value {
    let pts = s.evidence.link_pinboard(
        read_str(p, "from_doc", "doc_1"),
        read_str(p, "to_doc", "doc_2"),
        read_f64(p, "sag", 0.12),
    );
    json!({ "link_count": s.evidence.links.len(), "points": pts })
}

fn cmd_data_build_chart(s: &mut DocuForgeSession, p: &Value) -> Value {
    let kind = match read_str(p, "kind", "bar").to_ascii_lowercase().as_str() {
        "line" => ChartKind::Line,
        "crash" => ChartKind::Crash,
        _ => ChartKind::Bar,
    };
    let labels: Vec<String> = p
        .get("labels")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let values: Vec<f64> = p
        .get("values")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    s.data.build_chart(read_str(p, "title", "Chart"), kind, labels, values);
    s.data.chart.reveal_t = clamp_finite(read_f64(p, "reveal_t", 1.0), 0.0, 1.0, 1.0);
    s.active_studio = DocuSubStudio::CinemaData;
    json!({ "chart": s.data.chart })
}

fn cmd_data_money_counter(s: &mut DocuForgeSession, p: &Value) -> Value {
    let target = read_f64(p, "target", 1_000_000_000.0);
    let progress = clamp_finite(read_f64(p, "progress", 1.0), 0.0, 1.0, 1.0);
    let prefix = read_str(p, "prefix", "$");
    s.data.counter_target = target;
    s.data.counter_progress = progress;
    s.data.counter_prefix = prefix.clone();
    let (val, formatted) = format_money_counter(target, progress, &prefix);
    json!({ "value": val, "formatted": formatted })
}

fn cmd_data_scale_stack(s: &mut DocuForgeSession, p: &Value) -> Value {
    let items: Vec<(String, f64)> = p
        .get("items")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let lbl = item.get("label").and_then(Value::as_str).unwrap_or("Item").to_string();
                    let val = item.get("value").and_then(Value::as_f64)?;
                    Some((lbl, val))
                })
                .collect()
        })
        .unwrap_or_default();
    let unit = read_f64(p, "unit_value", 1_000_000.0);
    s.data.stacks = compute_scale_stacks(&items, unit);
    json!({ "stacks": s.data.stacks })
}

fn cmd_data_connection_web(s: &mut DocuForgeSession, p: &Value) -> Value {
    let nodes: Vec<ConnectionNode> = p
        .get("nodes")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let edges: Vec<ConnectionEdge> = p
        .get("edges")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let iters = p.get("iterations").and_then(Value::as_u64).unwrap_or(16) as usize;
    s.data.playhead_s = read_f64(p, "playhead_s", s.data.playhead_s);
    let relaxed = evaluate_connection_web(&nodes, &edges, iters);
    s.data.nodes = relaxed;
    s.data.edges = edges;
    json!({ "nodes": s.data.nodes, "edge_count": s.data.edges.len() })
}

fn cmd_parallax_slice(s: &mut DocuForgeSession, p: &Value) -> Value {
    let w = p.get("width").and_then(Value::as_u64).unwrap_or(8).clamp(1, 64) as u32;
    let h = p.get("height").and_then(Value::as_u64).unwrap_or(8).clamp(1, 64) as u32;
    let planes = p.get("plane_count").and_then(Value::as_u64).unwrap_or(4).clamp(1, 8) as usize;
    let mut synth = vec![0u8; (w as usize) * (h as usize) * 4];
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            let v = (((x + y) * 255) / (w + h).max(1)) as u8;
            synth[idx] = v;
            synth[idx + 1] = v;
            synth[idx + 2] = v;
            synth[idx + 3] = 255;
        }
    }
    let layers = slice_rgba_depth_planes(&synth, w, h, planes);
    s.parallax.source_width = w;
    s.parallax.source_height = h;
    s.parallax.plane_count = layers.len();
    s.parallax.cached_planes = layers;
    s.active_studio = DocuSubStudio::PhotoParallax;
    json!({ "plane_count": s.parallax.plane_count, "width": w, "height": h })
}

fn cmd_parallax_atmo(s: &mut DocuForgeSession, p: &Value) -> Value {
    let kind = match read_str(p, "kind", "dust").to_ascii_lowercase().as_str() {
        "smoke" => AtmosphereKind::Smoke,
        "rain" => AtmosphereKind::Rain,
        "none" => AtmosphereKind::None,
        _ => AtmosphereKind::Dust,
    };
    let density = clamp_finite(read_f64(p, "density", 0.45), 0.0, 1.0, 0.45);
    let time_s = read_f64(p, "time_s", s.parallax.playhead_s);
    s.parallax.atmosphere = kind;
    s.parallax.atmosphere_density = density;
    s.parallax.playhead_s = time_s;
    let count = generate_atmosphere_particles(kind, density, time_s).len();
    json!({ "atmosphere": kind, "density": density, "particle_count": count })
}

fn cmd_parallax_camera(s: &mut DocuForgeSession, p: &Value) -> Value {
    s.parallax.set_camera_push(
        read_f64(p, "dolly", 0.18),
        read_f64(p, "pan_x", 0.04),
        read_f64(p, "pan_y", -0.02),
        read_f64(p, "fov_deg", 40.0),
    );
    json!({ "camera": s.parallax.camera })
}

fn cmd_puppet_rig(s: &mut DocuForgeSession, p: &Value) -> Value {
    let bones: Vec<BoneNode> = p
        .get("bones")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    if !bones.is_empty() {
        s.puppet.bones = bones;
    }
    let target = read_vec2(p, "target", Vec2::new(0.4, 0.1));
    let iters = p.get("iterations").and_then(Value::as_u64).unwrap_or(8) as usize;
    s.puppet.ik_target = target;
    let pts: Vec<Vec2> = if s.puppet.bones.is_empty() {
        vec![Vec2::new(0.0, 0.0), Vec2::new(0.25, 0.0), Vec2::new(0.5, 0.0)]
    } else {
        s.puppet.bones.iter().map(|b| b.position).collect()
    };
    let solved = solve_fabrik_2d(&pts, target, iters);
    s.active_studio = DocuSubStudio::PuppetRig2d;
    json!({ "joints": solved, "bone_count": s.puppet.bones.len() })
}

fn cmd_puppet_voice(s: &mut DocuForgeSession, p: &Value) -> Value {
    let samples: Vec<f32> = p
        .get("samples")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let sr = p.get("sample_rate_hz").and_then(Value::as_u64).unwrap_or(16_000) as u32;
    let hop = p.get("hop_ms").and_then(Value::as_u64).unwrap_or(40) as u32;
    s.puppet.visemes = audio_pcm_to_visemes(&samples, sr, hop);
    json!({ "viseme_count": s.puppet.visemes.len(), "visemes": s.puppet.visemes })
}

fn cmd_puppet_head_pose(s: &mut DocuForgeSession, p: &Value) -> Value {
    let rig = s.puppet.apply_head_pose(HeadPoseInput {
        yaw_deg: read_f64(p, "yaw_deg", 0.0),
        pitch_deg: read_f64(p, "pitch_deg", 0.0),
        roll_deg: read_f64(p, "roll_deg", 0.0),
        blink: read_f64(p, "blink", 0.0),
        mouth_open: read_f64(p, "mouth_open", 0.0),
    });
    json!({ "head_pose": rig })
}

fn cmd_zoom_add_layer(s: &mut DocuForgeSession, p: &Value) -> Value {
    let id = read_str(p, "id", &format!("layer_{}", s.zoom.layers.len() + 1));
    s.zoom.add_layer(OctaveLayer {
        id: id.clone(),
        label: read_str(p, "label", "Octave Layer"),
        octave: read_f64(p, "octave", 0.0),
        center: read_vec2(p, "center", Vec2::new(0.0, 0.0)),
        tint: [0.22, 0.74, 0.97],
    });
    s.active_studio = DocuSubStudio::InfiniteZoom;
    json!({ "id": id, "layer_count": s.zoom.layers.len() })
}

fn cmd_zoom_eval(s: &mut DocuForgeSession, p: &Value) -> Value {
    let octave = read_f64(p, "octave", s.zoom.camera.octave);
    let samples = s.zoom.evaluate_at_octave(octave);
    json!({ "camera_octave": s.zoom.camera.octave, "samples": samples })
}

fn cmd_history_add(s: &mut DocuForgeSession, p: &Value) -> Value {
    s.history.add_event(EraEvent {
        year: read_f64(p, "year", 1969.0),
        title: read_str(p, "title", "Historic Event"),
        subtitle: read_str(p, "subtitle", ""),
        era_label: read_str(p, "era_label", "Modern Era"),
        stamp_label: read_str(p, "stamp_label", "ARCHIVE"),
    });
    s.active_studio = DocuSubStudio::HistoryTimeline;
    json!({ "event_count": s.history.events.len() })
}

fn cmd_history_scroll(s: &mut DocuForgeSession, p: &Value) -> Value {
    let sample = s.history.scroll_to_year(
        read_f64(p, "year", 2026.0),
        read_f64(p, "progress", 1.0),
    );
    json!({ "sample": sample })
}

fn cmd_xray_cutaway(s: &mut DocuForgeSession, p: &Value) -> Value {
    s.xray.set_cutaway_plane(
        p.get("enabled").and_then(Value::as_bool).unwrap_or(true),
        read_vec3(p, "normal", Vec3::new(0.0, 0.0, 1.0)),
        read_f64(p, "offset", 0.0),
        read_f64(p, "rim_glow", 0.9),
    );
    s.active_studio = DocuSubStudio::XrayExploded;
    json!({ "cutaway": s.xray.cutaway })
}

fn cmd_xray_explode(s: &mut DocuForgeSession, p: &Value) -> Value {
    let parts: Option<Vec<ExplodedPart>> = p
        .get("parts")
        .and_then(|v| serde_json::from_value(v.clone()).ok());
    s.xray.explode_parts(read_f64(p, "explode_t", 0.5), parts);
    json!({ "explode_t": s.xray.explode_t, "parts": s.xray.parts })
}

fn cmd_physics_add_body(s: &mut DocuForgeSession, p: &Value) -> Value {
    let id = read_str(p, "id", &format!("body_{}", s.physics.bodies.len() + 1));
    s.physics.add_body(RigidBody {
        id: id.clone(),
        position: read_vec3(p, "position", Vec3::new(0.0, 2.5, 0.0)),
        velocity: read_vec3(p, "velocity", Vec3::new(0.0, 0.0, 0.0)),
        mass: read_f64(p, "mass", 1.0),
        radius: read_f64(p, "radius", 0.2),
        restitution: read_f64(p, "restitution", 0.62),
        friction: read_f64(p, "friction", 0.15),
    });
    s.active_studio = DocuSubStudio::MotionPhysics;
    json!({ "id": id, "body_count": s.physics.bodies.len() })
}

fn cmd_physics_add_cable(s: &mut DocuForgeSession, p: &Value) -> Value {
    let id = read_str(p, "id", &format!("cable_{}", s.physics.cables.len() + 1));
    let segs = p.get("segments").and_then(Value::as_u64).unwrap_or(10) as usize;
    s.physics.add_cable(
        id.clone(),
        read_vec3(p, "start", Vec3::new(-2.0, 3.0, 0.0)),
        read_vec3(p, "end", Vec3::new(2.0, 3.0, 0.0)),
        segs,
        read_f64(p, "slack", 0.1),
    );
    json!({ "id": id, "cable_count": s.physics.cables.len() })
}

fn cmd_physics_add_domino(s: &mut DocuForgeSession, p: &Value) -> Value {
    let id = read_str(p, "id", &format!("domino_{}", s.physics.dominos.len() + 1));
    let count = p.get("count").and_then(Value::as_u64).unwrap_or(8) as usize;
    s.physics.add_domino_chain(
        id.clone(),
        count,
        read_f64(p, "spacing", 0.35),
        read_f64(p, "impulse", 4.5),
    );
    json!({ "id": id, "chain_count": s.physics.dominos.len() })
}

fn cmd_physics_step(s: &mut DocuForgeSession, p: &Value) -> Value {
    let substeps = s.physics.step_simulation(read_f64(p, "duration_s", 0.25));
    json!({
        "substeps": substeps,
        "total_substeps": s.physics.total_substeps,
        "elapsed_s": s.physics.elapsed_s,
    })
}

fn cmd_story_plan(s: &mut DocuForgeSession, p: &Value) -> Value {
    s.story.plan_tension_arc(
        read_str(p, "title", "Documentary Feature"),
        read_f64(p, "total_duration_s", 360.0),
    );
    let (tension, sub_db, drone) = tension_audio_envelope(&s.story.beats, s.story.playhead_s);
    s.active_studio = DocuSubStudio::StoryDirector;
    json!({
        "beats": s.story.beats,
        "tension": tension,
        "sub_bass_db": sub_db,
        "drone_gain": drone,
    })
}

fn cmd_story_chapters(s: &mut DocuForgeSession) -> Value {
    let chapters = s.story.generate_chapters().to_vec();
    json!({ "chapter_count": chapters.len(), "chapters": chapters })
}

fn cmd_story_citation(s: &mut DocuForgeSession, p: &Value) -> Value {
    let id = read_str(p, "id", &format!("cite_{}", s.story.citations.len() + 1));
    s.story.add_citation(SourceCitation {
        id: id.clone(),
        source_name: read_str(p, "source_name", "Archive Filing"),
        reference_date: read_str(p, "reference_date", "2026-01-01"),
        url_or_archive: read_str(p, "url_or_archive", "Box 14 / Folder 3"),
        start_s: read_f64(p, "start_s", 0.0),
        end_s: read_f64(p, "end_s", 8.0),
    });
    json!({ "id": id, "citation_count": s.story.citations.len() })
}

fn cmd_render_frame(s: &mut DocuForgeSession, p: &Value) -> Value {
    let mw = p.get("width").and_then(Value::as_u64).unwrap_or(640) as u32;
    let mh = p.get("height").and_then(Value::as_u64).unwrap_or(360) as u32;
    let (w, h, px) = render_preview_rgba(s, mw, mh);
    let b64 = encode_base64(&px);
    s.last_frame = px;
    json!({
        "studio": s.active_studio.slug(),
        "width": w,
        "height": h,
        "rgba_base64": b64,
    })
}
