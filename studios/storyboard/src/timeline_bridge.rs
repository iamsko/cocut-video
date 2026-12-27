//! 1-Click "Build CoCut Timeline" bridge compiling a [`Storyboard`] into a clean,
//! deterministic CoCut Edit timeline blueprint JSON.
//!
//! Aligns clip start/duration math to CoCut's exact integer tick base
//! (`254_016_000_000` ticks/sec, matching `cocut_time::TICKS_PER_SECOND`) and maps
//! shot cards, beat-sheet columns, dialogue/VO durations, Motion VFX tags, and
//! SoundForge SFX cues onto dedicated Edit tracks, chapter markers, timed captions,
//! and cross-studio handoff descriptors.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::canvas::{
    BoardError, BoardItemKind, DEFAULT_FPS, Storyboard, sanitize_duration_sec, sanitize_f64,
};

/// Exact CoCut media tick base (matches `cocut_time::TICKS_PER_SECOND`).
pub const COCUT_TICKS_PER_SECOND: i64 = 254_016_000_000;

/// Schema version for the CoCut Edit timeline blueprint JSON.
pub const TIMELINE_BRIDGE_SCHEMA_VERSION: u32 = 1;

/// Configuration options for compiling a storyboard into an Edit timeline plan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimelineBridgeOptions {
    #[serde(default)]
    pub sequence_name: Option<String>,
    #[serde(default = "default_bridge_fps")]
    pub fps: f64,
    #[serde(default = "default_bridge_width")]
    pub width: u32,
    #[serde(default = "default_bridge_height")]
    pub height: u32,
    #[serde(default)]
    pub gap_sec: f64,
    #[serde(default = "default_true")]
    pub include_captions: bool,
    #[serde(default = "default_true")]
    pub include_sfx: bool,
    #[serde(default = "default_true")]
    pub include_vfx: bool,
}

fn default_bridge_fps() -> f64 {
    DEFAULT_FPS
}

fn default_bridge_width() -> u32 {
    1920
}

fn default_bridge_height() -> u32 {
    1080
}

fn default_true() -> bool {
    true
}

impl Default for TimelineBridgeOptions {
    fn default() -> Self {
        Self {
            sequence_name: None,
            fps: DEFAULT_FPS,
            width: 1920,
            height: 1080,
            gap_sec: 0.0,
            include_captions: true,
            include_sfx: true,
            include_vfx: true,
        }
    }
}

/// Kind of track emitted inside [`EditTimelinePlan`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimelineTrackKind {
    Video,
    VfxOverlay,
    Voiceover,
    Sfx,
}

/// One scheduled clip placeholder or cue clip on a timeline track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimelineClipPlan {
    pub clip_id: u64,
    pub source_item_id: u64,
    pub shot_number: String,
    pub name: String,
    pub start_sec: f64,
    pub duration_sec: f64,
    pub start_ticks: i64,
    pub duration_ticks: i64,
    pub color_hex: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub camera_move: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens_mm: Option<u16>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub thumbnail_ref: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

/// A single timeline track (`V1`, `V2`, `A1`, `A2`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimelineTrackPlan {
    pub track_index: usize,
    pub name: String,
    pub kind: TimelineTrackKind,
    pub clips: Vec<TimelineClipPlan>,
}

/// Sequence marker placed at beat column starts or key shot cut points.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimelineMarkerPlan {
    pub name: String,
    pub comment: String,
    pub time_sec: f64,
    pub time_ticks: i64,
    pub color_hex: String,
    pub kind: String,
}

/// Timed subtitle/caption entry generated from shot dialogue/VO.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimelineCaptionPlan {
    pub index: usize,
    pub shot_number: String,
    pub speaker: String,
    pub text: String,
    pub start_sec: f64,
    pub end_sec: f64,
    pub start_ticks: i64,
    pub end_ticks: i64,
}

/// Audio cue descriptor for CoCut Edit / SoundForge synthesis handoff.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioCuePlan {
    pub id: u64,
    pub shot_number: String,
    pub cue_kind: String,
    pub label: String,
    pub start_sec: f64,
    pub duration_sec: f64,
    pub start_ticks: i64,
    pub duration_ticks: i64,
    pub suggested_recipe: String,
}

/// Motion VFX handoff descriptor generated from shot VFX tags.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VfxHandoffPlan {
    pub id: u64,
    pub shot_number: String,
    pub tag: String,
    pub start_sec: f64,
    pub duration_sec: f64,
    pub start_ticks: i64,
    pub duration_ticks: i64,
    pub target_studio: String,
}

/// Complete CoCut Edit timeline blueprint compiled from a [`Storyboard`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EditTimelinePlan {
    pub schema_version: u32,
    pub source_board_id: String,
    pub sequence_name: String,
    pub fps: f64,
    pub ticks_per_second: i64,
    pub width: u32,
    pub height: u32,
    pub shot_count: usize,
    pub total_duration_sec: f64,
    pub total_ticks: i64,
    pub tracks: Vec<TimelineTrackPlan>,
    pub markers: Vec<TimelineMarkerPlan>,
    pub captions: Vec<TimelineCaptionPlan>,
    pub audio_cues: Vec<AudioCuePlan>,
    pub vfx_handoffs: Vec<VfxHandoffPlan>,
}

/// Convert a non-negative finite duration in seconds into exact CoCut ticks.
pub fn seconds_to_ticks(sec: f64) -> i64 {
    let clamped = sanitize_f64(sec, 0.0).clamp(0.0, 86_400.0 * 30.0);
    let raw = (clamped * (COCUT_TICKS_PER_SECOND as f64)).round();
    if !raw.is_finite() || raw <= 0.0 {
        0
    } else if raw >= (i64::MAX as f64) {
        i64::MAX
    } else {
        raw as i64
    }
}

struct TimelineBuilder<'a> {
    options: &'a TimelineBridgeOptions,
    col_lookup: BTreeMap<u64, (String, String)>,
    v1_clips: Vec<TimelineClipPlan>,
    v2_vfx_clips: Vec<TimelineClipPlan>,
    a1_vo_clips: Vec<TimelineClipPlan>,
    a2_sfx_clips: Vec<TimelineClipPlan>,
    markers: Vec<TimelineMarkerPlan>,
    captions: Vec<TimelineCaptionPlan>,
    audio_cues: Vec<AudioCuePlan>,
    vfx_handoffs: Vec<VfxHandoffPlan>,
    next_clip_id: u64,
    next_cue_id: u64,
    last_column_id: Option<u64>,
}

impl<'a> TimelineBuilder<'a> {
    fn new(board: &Storyboard, options: &'a TimelineBridgeOptions) -> Self {
        let col_lookup = board
            .items
            .iter()
            .filter_map(|(&id, it)| match &it.kind {
                BoardItemKind::SectionColumn(c) => Some((id, (c.title.clone(), c.color_hex.clone()))),
                _ => None,
            })
            .collect();
        Self {
            options,
            col_lookup,
            v1_clips: Vec::new(),
            v2_vfx_clips: Vec::new(),
            a1_vo_clips: Vec::new(),
            a2_sfx_clips: Vec::new(),
            markers: Vec::new(),
            captions: Vec::new(),
            audio_cues: Vec::new(),
            vfx_handoffs: Vec::new(),
            next_clip_id: 1,
            next_cue_id: 1,
            last_column_id: None,
        }
    }

    fn alloc_clip_id(&mut self) -> u64 {
        let id = self.next_clip_id;
        self.next_clip_id = self.next_clip_id.saturating_add(1);
        id
    }

    fn alloc_cue_id(&mut self) -> u64 {
        let id = self.next_cue_id;
        self.next_cue_id = self.next_cue_id.saturating_add(1);
        id
    }

    fn push_shot(&mut self, item_id: u64, shot: &crate::canvas::ShotCardData, start_sec: f64, dur: f64) {
        let start_ticks = seconds_to_ticks(start_sec);
        let dur_ticks = seconds_to_ticks(dur);
        let [r, g, b] = shot.status.rgb();
        let status_hex = format!("#{r:02X}{g:02X}{b:02X}");

        self.push_beat_marker(shot, start_sec, start_ticks);
        self.markers.push(TimelineMarkerPlan {
            name: format!("Shot {}", shot.shot_number),
            comment: if shot.scene_heading.is_empty() {
                shot.title.clone()
            } else {
                format!("{} — {}", shot.scene_heading, shot.title)
            },
            time_sec: start_sec,
            time_ticks: start_ticks,
            color_hex: status_hex.clone(),
            kind: "shot".to_owned(),
        });

        let v1_id = self.alloc_clip_id();
        self.v1_clips.push(TimelineClipPlan {
            clip_id: v1_id,
            source_item_id: item_id,
            shot_number: shot.shot_number.clone(),
            name: format!("{} · {}", shot.shot_number, shot.title),
            start_sec,
            duration_sec: dur,
            start_ticks,
            duration_ticks: dur_ticks,
            color_hex: status_hex,
            camera_move: shot.camera_move.label().to_owned(),
            lens_mm: Some(shot.lens_mm),
            thumbnail_ref: shot.thumbnail_ref.clone(),
            notes: shot.action_notes.clone(),
        });

        if self.options.include_vfx && !shot.vfx_cues.is_empty() {
            self.push_vfx(item_id, shot, start_sec, dur, start_ticks, dur_ticks);
        }
        if !shot.dialogue_vo.trim().is_empty() {
            self.push_voiceover(item_id, shot, start_sec, dur, start_ticks, dur_ticks);
        }
        if self.options.include_sfx && !shot.sfx_cues.is_empty() {
            self.push_sfx(item_id, shot, start_sec, dur);
        }
    }

    fn push_beat_marker(&mut self, shot: &crate::canvas::ShotCardData, start_sec: f64, start_ticks: i64) {
        if shot.beat_column_id.is_some() && shot.beat_column_id != self.last_column_id {
            if let Some(cid) = shot.beat_column_id
                && let Some((col_title, col_hex)) = self.col_lookup.get(&cid)
            {
                self.markers.push(TimelineMarkerPlan {
                    name: col_title.clone(),
                    comment: format!("Beat section start ({})", shot.shot_number),
                    time_sec: start_sec,
                    time_ticks: start_ticks,
                    color_hex: col_hex.clone(),
                    kind: "beat_column".to_owned(),
                });
            }
            self.last_column_id = shot.beat_column_id;
        }
    }

    fn push_vfx(
        &mut self,
        item_id: u64,
        shot: &crate::canvas::ShotCardData,
        start_sec: f64,
        dur: f64,
        start_ticks: i64,
        dur_ticks: i64,
    ) {
        let vfx_joined = shot.vfx_cues.join(", ");
        let v2_id = self.alloc_clip_id();
        self.v2_vfx_clips.push(TimelineClipPlan {
            clip_id: v2_id,
            source_item_id: item_id,
            shot_number: shot.shot_number.clone(),
            name: format!("VFX: {vfx_joined}"),
            start_sec,
            duration_sec: dur,
            start_ticks,
            duration_ticks: dur_ticks,
            color_hex: "#9B7AC8".to_owned(),
            camera_move: String::new(),
            lens_mm: None,
            thumbnail_ref: String::new(),
            notes: vfx_joined,
        });
        for tag in &shot.vfx_cues {
            let hid = self.alloc_cue_id();
            self.vfx_handoffs.push(VfxHandoffPlan {
                id: hid,
                shot_number: shot.shot_number.clone(),
                tag: tag.clone(),
                start_sec,
                duration_sec: dur,
                start_ticks,
                duration_ticks: dur_ticks,
                target_studio: "motion".to_owned(),
            });
        }
    }

    fn push_voiceover(
        &mut self,
        item_id: u64,
        shot: &crate::canvas::ShotCardData,
        start_sec: f64,
        dur: f64,
        start_ticks: i64,
        dur_ticks: i64,
    ) {
        let vo_id = self.alloc_clip_id();
        let speaker = if shot.speaker.trim().is_empty() {
            "Dialogue".to_owned()
        } else {
            shot.speaker.trim().to_owned()
        };
        self.a1_vo_clips.push(TimelineClipPlan {
            clip_id: vo_id,
            source_item_id: item_id,
            shot_number: shot.shot_number.clone(),
            name: format!("VO · {speaker}"),
            start_sec,
            duration_sec: dur,
            start_ticks,
            duration_ticks: dur_ticks,
            color_hex: "#4C82C9".to_owned(),
            camera_move: String::new(),
            lens_mm: None,
            thumbnail_ref: String::new(),
            notes: shot.dialogue_vo.clone(),
        });
        let cue_id = self.alloc_cue_id();
        self.audio_cues.push(AudioCuePlan {
            id: cue_id,
            shot_number: shot.shot_number.clone(),
            cue_kind: "voiceover".to_owned(),
            label: format!("{speaker}: {}", shot.dialogue_vo.trim()),
            start_sec,
            duration_sec: dur,
            start_ticks,
            duration_ticks: dur_ticks,
            suggested_recipe: "dialogue_clean".to_owned(),
        });
        if self.options.include_captions {
            self.captions.push(TimelineCaptionPlan {
                index: self.captions.len() + 1,
                shot_number: shot.shot_number.clone(),
                speaker,
                text: shot.dialogue_vo.trim().to_owned(),
                start_sec,
                end_sec: start_sec + dur,
                start_ticks,
                end_ticks: start_ticks.saturating_add(dur_ticks),
            });
        }
    }

    fn push_sfx(&mut self, item_id: u64, shot: &crate::canvas::ShotCardData, start_sec: f64, dur: f64) {
        let per_cue = (dur / (shot.sfx_cues.len() as f64)).max(0.25);
        for (idx, cue) in shot.sfx_cues.iter().enumerate() {
            let cue_start = start_sec + (idx as f64) * per_cue;
            let cue_dur = per_cue.min((start_sec + dur - cue_start).max(0.1));
            let c_start_ticks = seconds_to_ticks(cue_start);
            let c_dur_ticks = seconds_to_ticks(cue_dur);
            let clip_id = self.alloc_clip_id();
            self.a2_sfx_clips.push(TimelineClipPlan {
                clip_id,
                source_item_id: item_id,
                shot_number: shot.shot_number.clone(),
                name: format!("SFX: {cue}"),
                start_sec: cue_start,
                duration_sec: cue_dur,
                start_ticks: c_start_ticks,
                duration_ticks: c_dur_ticks,
                color_hex: "#58947B".to_owned(),
                camera_move: String::new(),
                lens_mm: None,
                thumbnail_ref: String::new(),
                notes: cue.clone(),
            });
            let cue_id = self.alloc_cue_id();
            self.audio_cues.push(AudioCuePlan {
                id: cue_id,
                shot_number: shot.shot_number.clone(),
                cue_kind: "soundforge_sfx".to_owned(),
                label: cue.clone(),
                start_sec: cue_start,
                duration_sec: cue_dur,
                start_ticks: c_start_ticks,
                duration_ticks: c_dur_ticks,
                suggested_recipe: suggest_soundforge_recipe(cue),
            });
        }
    }
}

/// Compile a [`Storyboard`] into a CoCut Edit timeline blueprint ready for instant import.
pub fn build_edit_timeline_plan(board: &Storyboard, options: &TimelineBridgeOptions) -> EditTimelinePlan {
    let fps = sanitize_f64(options.fps, board.fps).clamp(1.0, 240.0);
    let width = options.width.clamp(64, 7680);
    let height = options.height.clamp(64, 4320);
    let gap_sec = sanitize_f64(options.gap_sec, 0.0).clamp(0.0, 30.0);
    let sequence_name = options
        .sequence_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{} - Assembly", board.title));

    let mut builder = TimelineBuilder::new(board, options);
    let mut cursor_sec = 0.0f64;
    let shots = board.ordered_shots();

    for item in &shots {
        let BoardItemKind::ShotCard(shot) = &item.kind else {
            continue;
        };
        let dur = sanitize_duration_sec(shot.duration_sec);
        builder.push_shot(item.id, shot, cursor_sec, dur);
        cursor_sec += dur + gap_sec;
    }

    let total_duration_sec = if shots.is_empty() { 0.0 } else { (cursor_sec - gap_sec).max(0.0) };
    let tracks = vec![
        TimelineTrackPlan { track_index: 0, name: "V1 · Shot Placeholders".to_owned(), kind: TimelineTrackKind::Video, clips: builder.v1_clips },
        TimelineTrackPlan { track_index: 1, name: "V2 · Motion VFX".to_owned(), kind: TimelineTrackKind::VfxOverlay, clips: builder.v2_vfx_clips },
        TimelineTrackPlan { track_index: 2, name: "A1 · Voiceover & Dialogue".to_owned(), kind: TimelineTrackKind::Voiceover, clips: builder.a1_vo_clips },
        TimelineTrackPlan { track_index: 3, name: "A2 · SoundForge SFX".to_owned(), kind: TimelineTrackKind::Sfx, clips: builder.a2_sfx_clips },
    ];

    EditTimelinePlan {
        schema_version: TIMELINE_BRIDGE_SCHEMA_VERSION,
        source_board_id: board.board_id.clone(),
        sequence_name,
        fps,
        ticks_per_second: COCUT_TICKS_PER_SECOND,
        width,
        height,
        shot_count: shots.len(),
        total_duration_sec,
        total_ticks: seconds_to_ticks(total_duration_sec),
        tracks,
        markers: builder.markers,
        captions: builder.captions,
        audio_cues: builder.audio_cues,
        vfx_handoffs: builder.vfx_handoffs,
    }
}

/// Serialize an [`EditTimelinePlan`] to deterministic pretty JSON.
pub fn timeline_plan_to_json(plan: &EditTimelinePlan) -> Result<String, BoardError> {
    Ok(serde_json::to_string_pretty(plan)?)
}

/// Deserialize an [`EditTimelinePlan`] from JSON.
pub fn timeline_plan_from_json(raw: &str) -> Result<EditTimelinePlan, BoardError> {
    Ok(serde_json::from_str(raw)?)
}

const SOUNDFORGE_RECIPES: &[(&[&str], &str)] = &[
    (&["thunder", "storm"], "thunderstorm"),
    (&["rain", "ocean", "water"], "ocean_waves"),
    (&["sub", "drop", "boom", "impact"], "sub_drop_impact"),
    (&["click", "dial", "ui"], "tactile_ui_click"),
    (&["metal", "breaker", "sword", "clunk"], "hydraulic_door"),
    (&["whoosh", "swish", "air"], "cloth_whoosh"),
    (&["glass", "shatter"], "glass_shatter"),
    (&["fire", "crackle"], "crackling_fire"),
    (&["riser", "swell", "tension"], "tension_riser"),
    (&["glitch", "oscilloscope", "hum"], "data_glitch_burst"),
];

/// Map a natural-language SFX cue tag to a CoCut SoundForge recipe slug.
fn suggest_soundforge_recipe(cue: &str) -> String {
    let lower = cue.to_ascii_lowercase();
    SOUNDFORGE_RECIPES
        .iter()
        .find_map(|(keys, slug)| keys.iter().any(|k| lower.contains(k)).then_some(*slug))
        .unwrap_or("cinematic_braam")
        .to_owned()
}
