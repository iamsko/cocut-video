//! Universal Command Palette (`Ctrl+K` / `Ctrl+Shift+P` / header search pill) spanning all CoCut
//! creative studios (Edit, Motion, Photo, Vector, Develop, plus modular Wave-2 studios and Suite).

use egui::{Align, Color32, CornerRadius, FontId, Key, Layout, Margin, Modifiers, Order, RichText, Sense, Stroke, StrokeKind, Vec2, vec2};
use serde_json::Value;

use crate::EditorApp;
use crate::dock::PanelKind;
use crate::panels::asset_shelf::ShelfTab;
use crate::state::{Mode, Tool};

/// Which studio a palette command belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StudioBadge {
    Edit,
    Motion,
    Photo,
    Vector,
    Develop,
    Suite,
}

impl StudioBadge {
    pub const ALL: [Self; 6] = [Self::Edit, Self::Motion, Self::Photo, Self::Vector, Self::Develop, Self::Suite];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Edit => "Edit",
            Self::Motion => "Motion",
            Self::Photo => "Photo",
            Self::Vector => "Vector",
            Self::Develop => "Develop",
            Self::Suite => "Suite",
        }
    }

    pub const fn tag(self) -> &'static str {
        match self {
            Self::Edit => "EDIT",
            Self::Motion => "MOTION",
            Self::Photo => "PHOTO",
            Self::Vector => "VECTOR",
            Self::Develop => "DEVELOP",
            Self::Suite => "SUITE",
        }
    }

    /// Subtle, refined studio badge palette (zero neon/gimmick styling).
    fn colors(self, dark: bool) -> (Color32, Color32) {
        if dark {
            match self {
                Self::Edit => (Color32::from_rgb(0x23, 0x30, 0x42), Color32::from_rgb(0x9a, 0xc0, 0xe8)),
                Self::Motion => (Color32::from_rgb(0x2d, 0x26, 0x3f), Color32::from_rgb(0xc1, 0xb0, 0xeb)),
                Self::Photo => (Color32::from_rgb(0x1f, 0x33, 0x3c), Color32::from_rgb(0x8c, 0xc8, 0xdc)),
                Self::Vector => (Color32::from_rgb(0x3a, 0x2e, 0x1f), Color32::from_rgb(0xe2, 0xbe, 0x87)),
                Self::Develop => (Color32::from_rgb(0x20, 0x34, 0x2c), Color32::from_rgb(0x93, 0xce, 0xb2)),
                Self::Suite => (Color32::from_rgb(0x2b, 0x2d, 0x33), Color32::from_rgb(0xc6, 0xc9, 0xd1)),
            }
        } else {
            match self {
                Self::Edit => (Color32::from_rgb(0xde, 0xe9, 0xf6), Color32::from_rgb(0x1e, 0x48, 0x73)),
                Self::Motion => (Color32::from_rgb(0xe8, 0xe2, 0xf6), Color32::from_rgb(0x47, 0x31, 0x78)),
                Self::Photo => (Color32::from_rgb(0xdc, 0xee, 0xf3), Color32::from_rgb(0x1b, 0x52, 0x63)),
                Self::Vector => (Color32::from_rgb(0xf4, 0xeb, 0xdc), Color32::from_rgb(0x6d, 0x49, 0x18)),
                Self::Develop => (Color32::from_rgb(0xdc, 0xef, 0xe6), Color32::from_rgb(0x1d, 0x57, 0x3f)),
                Self::Suite => (Color32::from_rgb(0xe6, 0xe8, 0xec), Color32::from_rgb(0x37, 0x3b, 0x44)),
            }
        }
    }
}

/// Action executed when a palette row is triggered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteAction {
    SwitchMode(Mode),
    EditMenu(&'static str),
    EditTool(Tool),
    EditPanel(PanelKind),
    EditEngine { id: &'static str, params_json: &'static str },
    StudioCommand { mode: Mode, id: &'static str, params_json: &'static str },
    NewStudioItem { cmd: &'static str, mode: Mode },
    ToggleAssetShelf,
    OpenMoodboard,
    SetTheme(&'static str),
    OpenSettings(&'static str),
    StatusHint(&'static str),
}

/// One searchable entry in the Universal Command Palette.
#[derive(Clone, Copy, Debug)]
pub struct PaletteCommand {
    pub key: &'static str,
    pub studio: StudioBadge,
    pub title: &'static str,
    pub shortcut: &'static str,
    pub hint: &'static str,
    pub keywords: &'static str,
    pub action: PaletteAction,
}

/// Persistent presentation state of the Universal Command Palette.
#[derive(Clone, Debug, Default)]
pub struct CommandPaletteState {
    pub open: bool,
    pub query: String,
    pub selected: usize,
    pub studio_filter: Option<StudioBadge>,
    pub focus_input: bool,
    pub scroll_to_selected: bool,
    pub recent: Vec<String>,
}

impl CommandPaletteState {
    pub fn open(&mut self) {
        self.open = true;
        self.selected = 0;
        self.focus_input = true;
        self.scroll_to_selected = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.focus_input = false;
    }

    pub fn toggle(&mut self) {
        if self.open {
            self.close();
        } else {
            self.open();
        }
    }

    fn record_recent(&mut self, key: &str) {
        self.recent.retain(|k| k != key);
        self.recent.insert(0, key.to_owned());
        if self.recent.len() > 12 {
            self.recent.truncate(12);
        }
    }
}

#[derive(Clone, Copy)]
struct PaletteColors {
    dark: bool,
    bg: Color32,
    header_bg: Color32,
    border: Color32,
    ink: Color32,
    muted: Color32,
    row_sel: Color32,
    row_hover: Color32,
    keycap_bg: Color32,
}

impl PaletteColors {
    fn for_mode(dark: bool) -> Self {
        if dark {
            Self {
                dark: true,
                bg: Color32::from_rgb(0x1c, 0x1e, 0x23),
                header_bg: Color32::from_rgb(0x22, 0x25, 0x2c),
                border: Color32::from_rgb(0x36, 0x3a, 0x45),
                ink: Color32::from_rgb(0xec, 0xee, 0xf2),
                muted: Color32::from_rgb(0x98, 0x9f, 0xad),
                row_sel: Color32::from_rgb(0x29, 0x2e, 0x3a),
                row_hover: Color32::from_rgb(0x23, 0x26, 0x2f),
                keycap_bg: Color32::from_rgb(0x2a, 0x2d, 0x36),
            }
        } else {
            Self {
                dark: false,
                bg: Color32::from_rgb(0xf8, 0xf9, 0xfb),
                header_bg: Color32::from_rgb(0xf0, 0xf2, 0xf6),
                border: Color32::from_rgb(0xd1, 0xd6, 0xe0),
                ink: Color32::from_rgb(0x1b, 0x1e, 0x24),
                muted: Color32::from_rgb(0x5b, 0x62, 0x70),
                row_sel: Color32::from_rgb(0xe3, 0xe9, 0xf4),
                row_hover: Color32::from_rgb(0xec, 0xf0, 0xf6),
                keycap_bg: Color32::from_rgb(0xe4, 0xe7, 0xee),
            }
        }
    }
}

/// Curated Universal Command Palette catalog spanning all studios + registered pro command IDs.
pub const COMMANDS: &[PaletteCommand] = &[
    // --- Suite ---
    PaletteCommand {
        key: "suite.mode.edit",
        studio: StudioBadge::Suite,
        title: "Switch to Edit Studio (Video & Audio)",
        shortcut: "Mode",
        hint: "Timeline editing, multicam, audio mastering, and captions",
        keywords: "video timeline cut editor nle",
        action: PaletteAction::SwitchMode(Mode::Edit),
    },
    PaletteCommand {
        key: "suite.mode.motion",
        studio: StudioBadge::Suite,
        title: "Switch to Motion Studio (VFX & 3D)",
        shortcut: "Mode",
        hint: "Keyframe animation, 3D extrusion, particles, and VFX compositing",
        keywords: "animation vfx comp 3d graphics",
        action: PaletteAction::SwitchMode(Mode::Motion),
    },
    PaletteCommand {
        key: "suite.mode.photo",
        studio: StudioBadge::Suite,
        title: "Switch to Photo Studio (Raster & 3D Camera)",
        shortcut: "Mode",
        hint: "Layered pixel painting, retouching, cutouts, and 3D mockup warps",
        keywords: "raster image paint layers retouch",
        action: PaletteAction::SwitchMode(Mode::Photo),
    },
    PaletteCommand {
        key: "suite.mode.vector",
        studio: StudioBadge::Suite,
        title: "Switch to Vector Studio (Illustration & Artboards)",
        shortcut: "Mode",
        hint: "Bezier paths, shape builder, 3D inflate, and scalable artboards",
        keywords: "svg bezier paths illustration logo artboard",
        action: PaletteAction::SwitchMode(Mode::Vector),
    },
    PaletteCommand {
        key: "suite.mode.develop",
        studio: StudioBadge::Suite,
        title: "Switch to Develop Studio (RAW & Color Lab)",
        shortcut: "Mode",
        hint: "Non-destructive RAW culling, film emulation, and 3-way grading",
        keywords: "raw catalog grading film lut cull",
        action: PaletteAction::SwitchMode(Mode::Develop),
    },
    PaletteCommand {
        key: "suite.mode.import",
        studio: StudioBadge::Suite,
        title: "Switch to Import Media",
        shortcut: "Mode",
        hint: "Browse local folders and ingest clips, stills, and audio",
        keywords: "media ingest browse files",
        action: PaletteAction::SwitchMode(Mode::Import),
    },
    PaletteCommand {
        key: "suite.mode.export",
        studio: StudioBadge::Suite,
        title: "Switch to Export & Delivery Queue",
        shortcut: "Mode",
        hint: "Render timelines, LUTs, and deliverables with progress queue",
        keywords: "render output deliver queue mp4",
        action: PaletteAction::SwitchMode(Mode::Export),
    },
    PaletteCommand {
        key: "suite.asset_shelf",
        studio: StudioBadge::Suite,
        title: "Toggle Unified Asset Shelf & Brand Kit",
        shortcut: "Ctrl+Shift+B",
        hint: "Shared swatches, logos, cutouts, LUTs, and templates across all studios",
        keywords: "brand kit swatches logos cutouts luts templates drawer",
        action: PaletteAction::ToggleAssetShelf,
    },
    PaletteCommand {
        key: "suite.moodboard",
        studio: StudioBadge::Suite,
        title: "Open Reference Moodboard & Eyedropper",
        shortcut: "",
        hint: "Pin visual references and sample colors straight into your Brand Kit",
        keywords: "moodboard reference color picker eyedropper palette",
        action: PaletteAction::OpenMoodboard,
    },
    PaletteCommand {
        key: "suite.theme.darkest",
        studio: StudioBadge::Suite,
        title: "Theme: Dark Studio (Default)",
        shortcut: "",
        hint: "Deep charcoal surfaces synchronized across all embedded studios",
        keywords: "appearance dark mode charcoal studio theme",
        action: PaletteAction::SetTheme("darkest"),
    },
    PaletteCommand {
        key: "suite.theme.dark",
        studio: StudioBadge::Suite,
        title: "Theme: Graphite Dark (Medium)",
        shortcut: "",
        hint: "Balanced mid-charcoal chrome across all embedded studios",
        keywords: "appearance medium dark grey gray theme",
        action: PaletteAction::SetTheme("dark"),
    },
    PaletteCommand {
        key: "suite.theme.light",
        studio: StudioBadge::Suite,
        title: "Theme: Daylight Light",
        shortcut: "",
        hint: "High-legibility light chrome synchronized across all studios",
        keywords: "appearance light mode bright theme",
        action: PaletteAction::SetTheme("light"),
    },
    PaletteCommand {
        key: "suite.save",
        studio: StudioBadge::Suite,
        title: "Save Project",
        shortcut: "Ctrl+S",
        hint: "Write project, brand kit, and all embedded studio documents",
        keywords: "file save disk write",
        action: PaletteAction::EditMenu("file.save"),
    },
    PaletteCommand {
        key: "suite.new.motion",
        studio: StudioBadge::Suite,
        title: "New Motion / 3D Composition",
        shortcut: "",
        hint: "Create a linked Motion composition and open Motion Studio",
        keywords: "create comp motion 3d",
        action: PaletteAction::NewStudioItem { cmd: "file.newMotionComp", mode: Mode::Motion },
    },
    PaletteCommand {
        key: "suite.new.photo",
        studio: StudioBadge::Suite,
        title: "New Photo / Design Document",
        shortcut: "",
        hint: "Create a layered raster document and open Photo Studio",
        keywords: "create photo canvas document",
        action: PaletteAction::NewStudioItem { cmd: "file.newPhotoDoc", mode: Mode::Photo },
    },
    PaletteCommand {
        key: "suite.new.vector",
        studio: StudioBadge::Suite,
        title: "New Vector / Illustration Document",
        shortcut: "",
        hint: "Create a vector artboard document and open Vector Studio",
        keywords: "create vector illustration artboard svg",
        action: PaletteAction::NewStudioItem { cmd: "file.newVectorDoc", mode: Mode::Vector },
    },
    PaletteCommand {
        key: "suite.new.develop",
        studio: StudioBadge::Suite,
        title: "New RAW Photo Library",
        shortcut: "",
        hint: "Initialize a non-destructive RAW catalog and open Develop Studio",
        keywords: "create raw library catalog develop",
        action: PaletteAction::NewStudioItem { cmd: "file.newPhotoLibrary", mode: Mode::Develop },
    },
    PaletteCommand {
        key: "suite.settings.appearance",
        studio: StudioBadge::Suite,
        title: "Open Appearance & Theme Settings",
        shortcut: "",
        hint: "Configure Dark/Light theme, accent color, contrast, and UI scale",
        keywords: "preferences theme scale font accent",
        action: PaletteAction::OpenSettings("appearance"),
    },
    PaletteCommand {
        key: "suite.settings.memory",
        studio: StudioBadge::Suite,
        title: "Open Performance & Low-Spec Memory Settings",
        shortcut: "",
        hint: "Tune RAM cache budget, auto-proxy mode, and weak-laptop optimizations",
        keywords: "preferences ram memory low spec proxy performance",
        action: PaletteAction::OpenSettings("memory"),
    },
    // Modular Wave-2 Sidecar Studios (discoverable via Ctrl+K)
    PaletteCommand {
        key: "suite.mod.soundforge",
        studio: StudioBadge::Suite,
        title: "Mod Studio: SoundForge (Physical Foley & Audio Synth)",
        shortcut: "Mod",
        hint: "Physical modal Foley SFX, 16-layer sound composer, and MIDI synth sidecar",
        keywords: "soundforge audio foley sfx midi synth mod",
        action: PaletteAction::StatusHint("SoundForge sidecar mod: place cocut-mod-sound.exe in mods/ to launch"),
    },
    PaletteCommand {
        key: "suite.mod.sculpt3d",
        studio: StudioBadge::Suite,
        title: "Mod Studio: Studio 3D (Modeling, Clay Sculpt & PBR)",
        shortcut: "Mod",
        hint: "Sub-D mesh modeling, BVH clay sculpting, and PBR lighting sidecar",
        keywords: "studio 3d sculpt clay mesh pbr gltf obj mod",
        action: PaletteAction::StatusHint("Studio 3D sidecar mod: place cocut-mod-3d.exe in mods/ to launch"),
    },
    PaletteCommand {
        key: "suite.mod.animate2d",
        studio: StudioBadge::Suite,
        title: "Mod Studio: Animate 2D (Cel, IK Rig & Auto Lip-Sync)",
        shortcut: "Mod",
        hint: "Cel flipbook animation, FABRIK skeletal IK, and automatic lip-sync sidecar",
        keywords: "animate 2d cel flipbook ik skeleton lipsync mod",
        action: PaletteAction::StatusHint("Animate 2D sidecar mod: place cocut-mod-anim2d.exe in mods/ to launch"),
    },
    PaletteCommand {
        key: "suite.mod.layoutdeck",
        studio: StudioBadge::Suite,
        title: "Mod Studio: Layout & Deck (Print PDF & Magic Move)",
        shortcut: "Mod",
        hint: "Multi-page layout, vector PDF preflight, and presentation deck sidecar",
        keywords: "layout deck print magazine pdf slides magic move mod",
        action: PaletteAction::StatusHint("Layout & Deck sidecar mod: place cocut-mod-layout.exe in mods/ to launch"),
    },
    PaletteCommand {
        key: "suite.mod.nodelab",
        studio: StudioBadge::Suite,
        title: "Mod Studio: NodeLab (Procedural Graph & WGSL Shaders)",
        shortcut: "Mod",
        hint: "Procedural visual node graph that publishes live WGSL shaders to mods/custom-fx/",
        keywords: "nodelab nodes shader wgsl procedural texture pbr mod",
        action: PaletteAction::StatusHint("NodeLab sidecar mod: place cocut-mod-nodelab.exe in mods/ to launch"),
    },
    PaletteCommand {
        key: "suite.mod.storyboard",
        studio: StudioBadge::Suite,
        title: "Mod Studio: Storyboard (Infinite Canvas & Fountain Script)",
        shortcut: "Mod",
        hint: "Infinite shot-list board, Fountain screenplay parser, and Edit timeline builder",
        keywords: "storyboard script fountain shots preproduction board mod",
        action: PaletteAction::StatusHint("Storyboard sidecar mod: place cocut-mod-board.exe in mods/ to launch"),
    },
    // --- Edit Studio (14 Pro Tools + Core Tools) ---
    PaletteCommand {
        key: "edit.beat_sync",
        studio: StudioBadge::Edit,
        title: "Beat-Sync Auto Cut Detector",
        shortcut: "",
        hint: "Detect musical beats and place beat-aligned timeline markers",
        keywords: "music rhythm tempo beat markers auto cut",
        action: PaletteAction::EditEngine { id: "edit.beatSyncDetect", params_json: "{}" },
    },
    PaletteCommand {
        key: "edit.kinetic_captions",
        studio: StudioBadge::Edit,
        title: "Kinetic Word-by-Word Captions",
        shortcut: "",
        hint: "Generate animated social/broadcast captions synced to dialogue",
        keywords: "subtitles karaoke text captions animated",
        action: PaletteAction::EditEngine { id: "edit.kineticCaptions", params_json: r#"{"style":"bold_pop"}"# },
    },
    PaletteCommand {
        key: "edit.auto_reframe",
        studio: StudioBadge::Edit,
        title: "Auto-Reframe 9:16 Vertical",
        shortcut: "",
        hint: "Reframe active sequence to vertical 9:16 keeping subject centered",
        keywords: "aspect ratio vertical shorts reels tiktok crop",
        action: PaletteAction::EditEngine { id: "edit.autoReframe", params_json: r#"{"aspect":"9:16"}"# },
    },
    PaletteCommand {
        key: "edit.audio_master",
        studio: StudioBadge::Edit,
        title: "Broadcast Audio Mastering (-14 LUFS)",
        shortcut: "",
        hint: "Normalize loudness, EQ polish, and true-peak limiter on master bus",
        keywords: "loudness lufs limiter voice broadcast audio",
        action: PaletteAction::EditEngine { id: "edit.audioMaster", params_json: r#"{"targetLufs":-14.0}"# },
    },
    PaletteCommand {
        key: "edit.auto_duck",
        studio: StudioBadge::Edit,
        title: "Auto-Duck Music Under Dialogue",
        shortcut: "",
        hint: "Generate smooth volume keyframes dipping music beds under speech",
        keywords: "ducking audio voiceover music volume keyframes",
        action: PaletteAction::EditEngine { id: "edit.autoDuck", params_json: "{}" },
    },
    PaletteCommand {
        key: "edit.remove_silence",
        studio: StudioBadge::Edit,
        title: "Remove Silence (Auto Jump-Cut)",
        shortcut: "",
        hint: "Detect silent pauses and ripple-delete dead air automatically",
        keywords: "silence trim dead air podcast jump cut",
        action: PaletteAction::EditEngine { id: "edit.removeSilence", params_json: "{}" },
    },
    PaletteCommand {
        key: "edit.adjustment_layer",
        studio: StudioBadge::Edit,
        title: "Add Adjustment Layer",
        shortcut: "",
        hint: "Insert a non-destructive color/FX adjustment layer over the timeline",
        keywords: "grade layer effects color span",
        action: PaletteAction::EditEngine { id: "edit.addAdjustmentLayer", params_json: r#"{"startSec":0.0,"endSec":10.0}"# },
    },
    PaletteCommand {
        key: "edit.transition",
        studio: StudioBadge::Edit,
        title: "Apply Pro Transition (Cross-Dissolve / Whip / Zoom)",
        shortcut: "",
        hint: "Insert a smooth transition across the selected edit point",
        keywords: "dissolve wipe zoom whip flash transition",
        action: PaletteAction::EditEngine { id: "edit.applyTransition", params_json: r#"{"kind":"cross_dissolve"}"# },
    },
    PaletteCommand {
        key: "edit.screen_studio",
        studio: StudioBadge::Edit,
        title: "Screen-Recording Auto-Zoom & Cursor Polish",
        shortcut: "",
        hint: "Smooth cursor motion, rounded frame backdrop, and smart click zoom",
        keywords: "screen recording tutorial zoom cursor backdrop",
        action: PaletteAction::EditEngine { id: "edit.screenStudioPolish", params_json: "{}" },
    },
    PaletteCommand {
        key: "edit.proxy_generate",
        studio: StudioBadge::Edit,
        title: "Generate 1/4-Res Editing Proxies",
        shortcut: "",
        hint: "Create lightweight playback proxies for silky scrubbing on any laptop",
        keywords: "proxy low spec quarter resolution fast playback",
        action: PaletteAction::EditEngine { id: "edit.proxyGenerate", params_json: r#"{"scale":"quarter"}"# },
    },
    PaletteCommand {
        key: "edit.multicam_sync",
        studio: StudioBadge::Edit,
        title: "Multicam Audio Waveform Sync",
        shortcut: "",
        hint: "Align multiple camera angles automatically by audio fingerprint",
        keywords: "multicam sync align cameras audio",
        action: PaletteAction::EditEngine { id: "edit.multicamSync", params_json: "{}" },
    },
    PaletteCommand {
        key: "edit.shot_match",
        studio: StudioBadge::Edit,
        title: "Shot Color Match (CIE L*a*b*)",
        shortcut: "",
        hint: "Match exposure and color balance between reference and target clips",
        keywords: "color match grade balance shot",
        action: PaletteAction::EditEngine { id: "edit.shotMatch", params_json: "{}" },
    },
    PaletteCommand {
        key: "edit.compound_clip",
        studio: StudioBadge::Edit,
        title: "Create Compound / Nested Clip",
        shortcut: "",
        hint: "Group selected timeline clips into a reusable nested sequence",
        keywords: "nest compound group sequence",
        action: PaletteAction::EditEngine { id: "edit.createCompoundClip", params_json: "{}" },
    },
    PaletteCommand {
        key: "edit.tool.selection",
        studio: StudioBadge::Edit,
        title: "Selection Tool",
        shortcut: "V",
        hint: "Select, move, and trim clips on the timeline",
        keywords: "pointer cursor select move",
        action: PaletteAction::EditTool(Tool::Selection),
    },
    PaletteCommand {
        key: "edit.tool.razor",
        studio: StudioBadge::Edit,
        title: "Razor Blade Tool",
        shortcut: "C",
        hint: "Split clips at any frame (Shift-click splits all tracks)",
        keywords: "cut blade split slice",
        action: PaletteAction::EditTool(Tool::Razor),
    },
    PaletteCommand {
        key: "edit.panel.color",
        studio: StudioBadge::Edit,
        title: "Open Color Grading Panel",
        shortcut: "",
        hint: "Curves, color wheels, LUTs, and vignette controls for video",
        keywords: "color wheels grade lut",
        action: PaletteAction::EditPanel(PanelKind::LumetriColor),
    },
    PaletteCommand {
        key: "edit.panel.scopes",
        studio: StudioBadge::Edit,
        title: "Open Video Scopes (Waveform & Vectorscope)",
        shortcut: "",
        hint: "Inspect luminance, RGB parade, and skin-tone line in real time",
        keywords: "scopes waveform vectorscope parade histogram",
        action: PaletteAction::EditPanel(PanelKind::LumetriScopes),
    },
    PaletteCommand {
        key: "edit.panel.mixer",
        studio: StudioBadge::Edit,
        title: "Open Audio Track Mixer",
        shortcut: "",
        hint: "Faders, pan knobs, inserts, and BS.1770 loudness metering",
        keywords: "audio mixer fader volume gain",
        action: PaletteAction::EditPanel(PanelKind::AudioTrackMixer),
    },
    // --- Motion Studio (11 Pro VFX Tools) ---
    PaletteCommand {
        key: "motion.extrude_3d",
        studio: StudioBadge::Motion,
        title: "3D Extruded Text & Vector Logo",
        shortcut: "",
        hint: "Extrude bevelled 3D titles and vector logos with PBR studio lighting",
        keywords: "3d extrude bevel text logo metallic gold",
        action: PaletteAction::StudioCommand { mode: Mode::Motion, id: "vfx.extrude3d", params_json: "{}" },
    },
    PaletteCommand {
        key: "motion.particles",
        studio: StudioBadge::Motion,
        title: "Particle & Physics Simulator",
        shortcut: "",
        hint: "Deterministic sparks, smoke, embers, confetti, rain, and curl-noise wind",
        keywords: "particles sparks smoke fire rain snow physics",
        action: PaletteAction::StudioCommand { mode: Mode::Motion, id: "vfx.particles", params_json: "{}" },
    },
    PaletteCommand {
        key: "motion.planar_track",
        studio: StudioBadge::Motion,
        title: "Planar Corner-Pin Motion Tracker",
        shortcut: "",
        hint: "Track 4-corner planar surfaces with multi-scale optical flow homography",
        keywords: "track planar corner pin screen replace homography",
        action: PaletteAction::StudioCommand { mode: Mode::Motion, id: "track.planarCornerPin", params_json: "{}" },
    },
    PaletteCommand {
        key: "motion.puppet_mesh",
        studio: StudioBadge::Motion,
        title: "Puppet Mesh Animation Rig",
        shortcut: "",
        hint: "Deform characters and cutouts with elastic TPS pins and wave drivers",
        keywords: "puppet mesh rig deform character pins",
        action: PaletteAction::StudioCommand { mode: Mode::Motion, id: "rig.puppetMesh", params_json: "{}" },
    },
    PaletteCommand {
        key: "motion.optical_halation",
        studio: StudioBadge::Motion,
        title: "Optical Lens Flare, 35mm Halation & Anamorphic Glow",
        shortcut: "",
        hint: "Multi-octave bloom, red-emulsion film halation, and anamorphic streaks",
        keywords: "glow flare halation anamorphic bloom optics",
        action: PaletteAction::StudioCommand { mode: Mode::Motion, id: "vfx.opticalHalation", params_json: "{}" },
    },
    PaletteCommand {
        key: "motion.data_templates",
        studio: StudioBadge::Motion,
        title: "Data-Driven Motion Templates (Charts & Callouts)",
        shortcut: "",
        hint: "Animated stat counters, bar/line charts, map routes, and pinned callouts",
        keywords: "chart counter callout infographic data map",
        action: PaletteAction::StudioCommand { mode: Mode::Motion, id: "template.dataMotion", params_json: "{}" },
    },
    PaletteCommand {
        key: "motion.audio_reactive",
        studio: StudioBadge::Motion,
        title: "Audio-Reactive Spectrum & Beat Driver",
        shortcut: "",
        hint: "Drive layer scale, glow, or visualizers directly from FFT audio bands",
        keywords: "audio reactive fft spectrum beat visualizer",
        action: PaletteAction::StudioCommand { mode: Mode::Motion, id: "audio.reactiveDriver", params_json: "{}" },
    },
    PaletteCommand {
        key: "motion.chroma_key",
        studio: StudioBadge::Motion,
        title: "Broadcast Chroma / Luma Keyer + Despill",
        shortcut: "",
        hint: "Green/blue screen keying with luminance-preserving edge despill",
        keywords: "greenscreen chroma key despill matte",
        action: PaletteAction::StudioCommand { mode: Mode::Motion, id: "key.chromaDespill", params_json: "{}" },
    },
    PaletteCommand {
        key: "motion.sketch_path",
        studio: StudioBadge::Motion,
        title: "Motion Sketch Path Recorder",
        shortcut: "",
        hint: "Record freehand motion paths simplified into smooth auto-orient splines",
        keywords: "motion sketch path spline auto orient keyframes",
        action: PaletteAction::StudioCommand { mode: Mode::Motion, id: "motion.sketchPath", params_json: "{}" },
    },
    PaletteCommand {
        key: "motion.glitch_crt",
        studio: StudioBadge::Motion,
        title: "Procedural Glitch, CRT, VHS & Pixel-Sort Pack",
        shortcut: "",
        hint: "Stylize layers with phosphor CRT scanlines, VHS tracking, or pixel-sort",
        keywords: "glitch crt vhs pixel sort retro stylize",
        action: PaletteAction::StudioCommand { mode: Mode::Motion, id: "vfx.glitchCrt", params_json: "{}" },
    },
    PaletteCommand {
        key: "motion.shape_morph",
        studio: StudioBadge::Motion,
        title: "Smart Shape-to-Shape Path Morph",
        shortcut: "",
        hint: "Twist-minimized cyclic path morphing with spring easing",
        keywords: "morph shape bezier transition vector",
        action: PaletteAction::StudioCommand { mode: Mode::Motion, id: "shape.smartMorph", params_json: "{}" },
    },
    // --- Photo Studio (12 Pro Tools + Core Tools & 3D Camera) ---
    PaletteCommand {
        key: "photo.mockup_3d",
        studio: StudioBadge::Photo,
        title: "3D Camera & Product Mockup Warp",
        shortcut: "",
        hint: "Wrap artwork onto cylinders, curved displays, boxes, phones, or cloth",
        keywords: "3d camera mockup cylinder device phone box warp",
        action: PaletteAction::StudioCommand { mode: Mode::Photo, id: "photo.mockup3d", params_json: "{}" },
    },
    PaletteCommand {
        key: "photo.subject_cutout",
        studio: StudioBadge::Photo,
        title: "One-Click Subject Cutout & Hair Refine",
        shortcut: "",
        hint: "Guided-filter subject isolation with hair fringe decontamination",
        keywords: "cutout remove background mask hair subject",
        action: PaletteAction::StudioCommand { mode: Mode::Photo, id: "photo.subjectCutout", params_json: "{}" },
    },
    PaletteCommand {
        key: "photo.freq_sep",
        studio: StudioBadge::Photo,
        title: "Frequency Separation Retouch Split",
        shortcut: "",
        hint: "Split active layer into lossless low-tone and high-texture layers",
        keywords: "retouch skin frequency separation texture tone",
        action: PaletteAction::StudioCommand { mode: Mode::Photo, id: "photo.frequencySeparate", params_json: "{}" },
    },
    PaletteCommand {
        key: "photo.heal_patch",
        studio: StudioBadge::Photo,
        title: "Content-Aware Poisson Patch Healing",
        shortcut: "J",
        hint: "Remove dust, wires, and blemishes with seamless Poisson blending",
        keywords: "heal patch remove blemish content aware retouch",
        action: PaletteAction::StudioCommand { mode: Mode::Photo, id: "photo.healPatch", params_json: "{}" },
    },
    PaletteCommand {
        key: "photo.layer_styles",
        studio: StudioBadge::Photo,
        title: "Non-Destructive Layer Styles (Bevel / Glow / Glass)",
        shortcut: "",
        hint: "Stack EDT bevel, multi-stroke, long 3D shadow, and frosted glass",
        keywords: "layer style bevel stroke glow shadow glassmorphism",
        action: PaletteAction::StudioCommand { mode: Mode::Photo, id: "photo.layerStyles", params_json: "{}" },
    },
    PaletteCommand {
        key: "photo.thumbnail_pop",
        studio: StudioBadge::Photo,
        title: "Thumbnail & Poster Builder (Rim-Light & Safe Guides)",
        shortcut: "",
        hint: "Format 16:9 / 9:16 posters with subject edge-pop and safe-zone HUD",
        keywords: "thumbnail poster youtube shorts rim light outline",
        action: PaletteAction::StudioCommand { mode: Mode::Photo, id: "photo.thumbnailPop", params_json: "{}" },
    },
    PaletteCommand {
        key: "photo.plan_slices",
        studio: StudioBadge::Photo,
        title: "Multi-Format Batch Slice Exporter",
        shortcut: "",
        hint: "Plan 1x/2x/3x PNG, WebP, AVIF, and social crop export slices",
        keywords: "slice export batch png webp avif social",
        action: PaletteAction::StudioCommand { mode: Mode::Photo, id: "photo.planSlices", params_json: "{}" },
    },
    PaletteCommand {
        key: "photo.liquify",
        studio: StudioBadge::Photo,
        title: "Real-Time Liquify & Warp Mesh",
        shortcut: "",
        hint: "Sculpt pixels smoothly with Push, Bloat, Pucker, and Twirl brushes",
        keywords: "liquify warp mesh push bloat twirl sculpt",
        action: PaletteAction::StudioCommand { mode: Mode::Photo, id: "photo.liquify", params_json: "{}" },
    },
    PaletteCommand {
        key: "photo.vanishing_point",
        studio: StudioBadge::Photo,
        title: "Vanishing Point Perspective Stamp",
        shortcut: "",
        hint: "Paint and stamp graphics in true 1/2/3-point perspective planes",
        keywords: "vanishing point perspective plane homography 3d camera",
        action: PaletteAction::StudioCommand { mode: Mode::Photo, id: "photo.vanishingPointStamp", params_json: "{}" },
    },
    PaletteCommand {
        key: "photo.materials",
        studio: StudioBadge::Photo,
        title: "Procedural Studio Materials (Chrome / Foil / Grain)",
        shortcut: "",
        hint: "Generate brushed metal, liquid chrome, foil, dither, and film grain",
        keywords: "material chrome foil paper dither grain texture",
        action: PaletteAction::StudioCommand { mode: Mode::Photo, id: "photo.proceduralMaterial", params_json: "{}" },
    },
    PaletteCommand {
        key: "photo.gradient_map",
        studio: StudioBadge::Photo,
        title: "Gradient Map & Duotone Split-Tone Lab",
        shortcut: "",
        hint: "Map tonal luminance onto editorial duotones and custom ramps",
        keywords: "gradient map duotone split tone colorize",
        action: PaletteAction::StudioCommand { mode: Mode::Photo, id: "photo.gradientMap", params_json: "{}" },
    },
    PaletteCommand {
        key: "photo.palette_contrast",
        studio: StudioBadge::Photo,
        title: "Dominant Palette Extractor & WCAG Contrast Audit",
        shortcut: "",
        hint: "Extract 6 dominant colors and verify AA/AAA text legibility",
        keywords: "palette contrast wcag colors extract variations",
        action: PaletteAction::StudioCommand { mode: Mode::Photo, id: "photo.paletteAndContrast", params_json: "{}" },
    },
    // --- Vector Studio (11 Pro Tools + Core Tools) ---
    PaletteCommand {
        key: "vector.shape_builder",
        studio: StudioBadge::Vector,
        title: "Live Shape Builder (Swipe Merge & Subtract)",
        shortcut: "Shift+M",
        hint: "Subdivide overlapping vector regions and merge or punch out cleanly",
        keywords: "shape builder boolean merge subtract union",
        action: PaletteAction::StudioCommand { mode: Mode::Vector, id: "vector.shapeBuilder", params_json: "{}" },
    },
    PaletteCommand {
        key: "vector.3d_inflate",
        studio: StudioBadge::Vector,
        title: "Live 3D Inflate, Extrude & Revolve",
        shortcut: "",
        hint: "Turn flat vector paths into shaded 3D icons with Motion handoff",
        keywords: "3d inflate extrude revolve vector bevel",
        action: PaletteAction::StudioCommand { mode: Mode::Vector, id: "vector.3dInflateExtrude", params_json: "{}" },
    },
    PaletteCommand {
        key: "vector.mesh_gradient",
        studio: StudioBadge::Vector,
        title: "Coons-Patch Mesh & Freeform Gradient",
        shortcut: "U",
        hint: "Paint silky multi-point vector mesh gradients with RGBA preview",
        keywords: "mesh gradient freeform coons color blend",
        action: PaletteAction::StudioCommand { mode: Mode::Vector, id: "vector.meshGradient", params_json: "{}" },
    },
    PaletteCommand {
        key: "vector.symmetry_pattern",
        studio: StudioBadge::Vector,
        title: "Kaleidoscope Symmetry & Seamless Pattern Studio",
        shortcut: "",
        hint: "1-16 axis live radial mirror and Grid/Brick/Hex SVG pattern tiles",
        keywords: "symmetry kaleidoscope mirror pattern repeat tile",
        action: PaletteAction::StudioCommand { mode: Mode::Vector, id: "vector.symmetryPattern", params_json: "{}" },
    },
    PaletteCommand {
        key: "vector.envelope_warp",
        studio: StudioBadge::Vector,
        title: "Variable Font & Envelope Text Warp",
        shortcut: "",
        hint: "Warp type and paths along Arc, Flag, Wave, Bulge, or Perspective quads",
        keywords: "envelope warp type text arc wave variable font",
        action: PaletteAction::StudioCommand { mode: Mode::Vector, id: "vector.envelopeWarp", params_json: "{}" },
    },
    PaletteCommand {
        key: "vector.harmony_recolor",
        studio: StudioBadge::Vector,
        title: "OKLCH Color Harmony & Artwork Recolor",
        shortcut: "",
        hint: "Recolor entire illustrations while preserving perceptual luminance",
        keywords: "harmony recolor oklch palette brand theme",
        action: PaletteAction::StudioCommand { mode: Mode::Vector, id: "vector.harmonyRecolor", params_json: "{}" },
    },
    PaletteCommand {
        key: "vector.auto_layout",
        studio: StudioBadge::Vector,
        title: "Responsive Auto-Layout Frame Solver",
        shortcut: "Shift+A",
        hint: "Flexbox-style Hug/Fill/Fixed spacing and padding for UI & cards",
        keywords: "auto layout flexbox spacing padding responsive ui",
        action: PaletteAction::StudioCommand { mode: Mode::Vector, id: "vector.autoLayout", params_json: "{}" },
    },
    PaletteCommand {
        key: "vector.component_sync",
        studio: StudioBadge::Vector,
        title: "Master Component & Variant Sync",
        shortcut: "",
        hint: "Propagate master symbol edits across instances keeping local overrides",
        keywords: "component symbol variant instance sync design system",
        action: PaletteAction::StudioCommand { mode: Mode::Vector, id: "vector.componentSync", params_json: "{}" },
    },
    PaletteCommand {
        key: "vector.halftone_engrave",
        studio: StudioBadge::Vector,
        title: "Vector Halftone, Engraving & Stipple",
        shortcut: "",
        hint: "Convert tonal artwork into crisp SVG halftone dots or woodcut ribbons",
        keywords: "halftone engrave stipple print retro dots svg",
        action: PaletteAction::StudioCommand { mode: Mode::Vector, id: "vector.halftoneEngrave", params_json: "{}" },
    },
    PaletteCommand {
        key: "vector.isometric_snap",
        studio: StudioBadge::Vector,
        title: "30-Deg Isometric Grid & Plane Snap",
        shortcut: "",
        hint: "Project shapes cleanly onto Top, Left, or Right isometric planes",
        keywords: "isometric grid plane snap 30 degree technical",
        action: PaletteAction::StudioCommand { mode: Mode::Vector, id: "vector.isometricSnap", params_json: "{}" },
    },
    PaletteCommand {
        key: "vector.taper_corners",
        studio: StudioBadge::Vector,
        title: "Variable Tapered Strokes, Live Corners & Offset Paths",
        shortcut: "Shift+W",
        hint: "Sculpt tapered calligraphic profiles, fillets, chamfers, and stacked offsets",
        keywords: "stroke taper width corners fillet chamfer offset path",
        action: PaletteAction::StudioCommand { mode: Mode::Vector, id: "vector.taperOffsetCorners", params_json: "{}" },
    },
    PaletteCommand {
        key: "vector.tool.pen",
        studio: StudioBadge::Vector,
        title: "Vector Pen Tool",
        shortcut: "P",
        hint: "Plot precision straight segments and cubic Bezier curves",
        keywords: "pen draw bezier anchor path",
        action: PaletteAction::StudioCommand { mode: Mode::Vector, id: "tool.select", params_json: r#"{"tool":"pen"}"# },
    },
    PaletteCommand {
        key: "vector.tool.direct_select",
        studio: StudioBadge::Vector,
        title: "Direct Selection Tool (Anchors & Handles)",
        shortcut: "A",
        hint: "Move individual anchor points, handles, and live corner widgets",
        keywords: "direct selection anchor node handle",
        action: PaletteAction::StudioCommand { mode: Mode::Vector, id: "tool.select", params_json: r#"{"tool":"directSelection"}"# },
    },
    // --- Develop Studio (12 Pro RAW & Grading Tools) ---
    PaletteCommand {
        key: "develop.film_halation",
        studio: StudioBadge::Develop,
        title: "Film Emulation & Halation Lab",
        shortcut: "",
        hint: "Portra 400, CineStill 800T, Velvia 50, Tri-X grain & red halation bloom",
        keywords: "film emulation analog portra cinestill halation grain",
        action: PaletteAction::StudioCommand { mode: Mode::Develop, id: "light.filmEmulate", params_json: "{}" },
    },
    PaletteCommand {
        key: "develop.local_masks",
        studio: StudioBadge::Develop,
        title: "Local Masks (Linear / Radial / Luminance / Color)",
        shortcut: "M",
        hint: "Sculpt localized exposure, clarity, and color with ruby mask overlay",
        keywords: "mask gradient radial linear luminance color local",
        action: PaletteAction::StudioCommand { mode: Mode::Develop, id: "light.localMask", params_json: "{}" },
    },
    PaletteCommand {
        key: "develop.color_wheels",
        studio: StudioBadge::Develop,
        title: "3-Way Color Grading Wheels & RGB Calibration",
        shortcut: "",
        hint: "Shadows / Midtones / Highlights lift-gamma-gain wheels + primaries",
        keywords: "color grading wheels shadows midtones highlights split toning",
        action: PaletteAction::StudioCommand { mode: Mode::Develop, id: "light.colorWheels", params_json: "{}" },
    },
    PaletteCommand {
        key: "develop.lens_dehaze",
        studio: StudioBadge::Develop,
        title: "Lens Correction, Upright & Atmospheric De-Haze",
        shortcut: "",
        hint: "Brown-Conrady distortion, CA fringe removal, keystone, and haze cut",
        keywords: "lens distortion upright perspective dehaze chromatic aberration",
        action: PaletteAction::StudioCommand { mode: Mode::Develop, id: "light.lensUprightDehaze", params_json: "{}" },
    },
    PaletteCommand {
        key: "develop.export_lut",
        studio: StudioBadge::Develop,
        title: "Export .cube 3D LUT (17x / 33x)",
        shortcut: "",
        hint: "Bake your Develop color grade into a portable .cube LUT for Edit & Photo",
        keywords: "lut cube 3d export color look",
        action: PaletteAction::StudioCommand { mode: Mode::Develop, id: "light.exportCubeLut", params_json: "{}" },
    },
    PaletteCommand {
        key: "develop.import_lut",
        studio: StudioBadge::Develop,
        title: "Import .cube 3D LUT (Tetrahedral)",
        shortcut: "",
        hint: "Load external .cube LUTs with high-accuracy tetrahedral interpolation",
        keywords: "lut cube 3d import tetrahedral",
        action: PaletteAction::StudioCommand { mode: Mode::Develop, id: "light.importCubeLut", params_json: "{}" },
    },
    PaletteCommand {
        key: "develop.cull_sync",
        studio: StudioBadge::Develop,
        title: "Rapid Culling & Selective Batch Sync",
        shortcut: "G",
        hint: "Fast pick/reject/star culling with selective module sync across shoots",
        keywords: "cull batch sync copy paste settings rate flag",
        action: PaletteAction::StudioCommand { mode: Mode::Develop, id: "light.cullBatchSync", params_json: "{}" },
    },
    PaletteCommand {
        key: "develop.wavelet_denoise",
        studio: StudioBadge::Develop,
        title: "Wavelet Denoise & Micro-Contrast",
        shortcut: "",
        hint: "3-level YCbCr wavelet noise reduction plus halo-free micro-contrast",
        keywords: "denoise noise reduction wavelet sharpen clarity structure",
        action: PaletteAction::StudioCommand { mode: Mode::Develop, id: "light.waveletDenoise", params_json: "{}" },
    },
    PaletteCommand {
        key: "develop.skin_sculptor",
        studio: StudioBadge::Develop,
        title: "Skin-Tone Protect Color Sculptor",
        shortcut: "",
        hint: "8-band HSL sculptor with automatic natural skin-tone protection mask",
        keywords: "skin tone portrait hsl color sculptor natural",
        action: PaletteAction::StudioCommand { mode: Mode::Develop, id: "light.skinProtectSculpt", params_json: "{}" },
    },
    PaletteCommand {
        key: "develop.relighter",
        studio: StudioBadge::Develop,
        title: "Atmospheric Relighter (Sun Glow & Depth Mist)",
        shortcut: "",
        hint: "Add directional key glow, golden-hour warmth, and luminance depth mist",
        keywords: "relight atmosphere lighting sun warmth mist golden hour",
        action: PaletteAction::StudioCommand { mode: Mode::Develop, id: "light.atmosphereRelight", params_json: "{}" },
    },
    PaletteCommand {
        key: "develop.gallery_frame",
        studio: StudioBadge::Develop,
        title: "Gallery Frame & EXIF Print Border Stamp",
        shortcut: "",
        hint: "Export with museum mat, instant frame, or 35mm film sprocket + EXIF",
        keywords: "border frame exif watermark gallery print",
        action: PaletteAction::StudioCommand { mode: Mode::Develop, id: "light.galleryFrameExport", params_json: "{}" },
    },
    PaletteCommand {
        key: "develop.recipes_xmp",
        studio: StudioBadge::Develop,
        title: "Preset Recipes & .xmp Sidecar Round-Trip",
        shortcut: "",
        hint: "Save, browse, and exchange non-destructive .xmp develop recipes",
        keywords: "preset recipe xmp sidecar look",
        action: PaletteAction::StudioCommand { mode: Mode::Develop, id: "light.presetRecipeXmp", params_json: "{}" },
    },
];

/// Fast fuzzy match score across title, studio tag, hint, and keywords.
/// Returns `Some(score)` (higher is better) when every query token matches, else `None`.
pub fn fuzzy_score(query: &str, cmd: &PaletteCommand) -> Option<i32> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Some(0);
    }
    let title_l = cmd.title.to_ascii_lowercase();
    let studio_l = cmd.studio.label().to_ascii_lowercase();
    let hint_l = cmd.hint.to_ascii_lowercase();
    let keys_l = cmd.keywords.to_ascii_lowercase();
    let shortcut_l = cmd.shortcut.to_ascii_lowercase();
    let haystack = format!("{studio_l} {title_l} {keys_l} {hint_l} {shortcut_l}");

    let mut total = 0i32;
    for raw_tok in trimmed.split_whitespace() {
        let tok = raw_tok.to_ascii_lowercase();
        if tok.is_empty() {
            continue;
        }
        if let Some(pos) = title_l.find(&tok) {
            let boundary = pos == 0 || !title_l.as_bytes()[pos.saturating_sub(1)].is_ascii_alphanumeric();
            total += if pos == 0 {
                120
            } else if boundary {
                95
            } else {
                70
            };
            total -= (pos as i32).min(30);
        } else if studio_l == tok || studio_l.starts_with(&tok) {
            total += 85;
        } else if keys_l.contains(&tok) {
            total += 55;
        } else if hint_l.contains(&tok) || shortcut_l.contains(&tok) {
            total += 35;
        } else if let Some(sub) = subsequence_score(&tok, &haystack) {
            total += sub;
        } else {
            return None;
        }
    }
    Some(total)
}

fn subsequence_score(needle: &str, haystack: &str) -> Option<i32> {
    let n_bytes = needle.as_bytes();
    let h_bytes = haystack.as_bytes();
    let mut ni = 0usize;
    let mut streak = 0i32;
    let mut score = 10i32;
    for (hi, &hb) in h_bytes.iter().enumerate() {
        if ni < n_bytes.len() && hb == n_bytes[ni] {
            ni += 1;
            streak += 1;
            score += 4 + streak * 2;
            if hi == 0 || !h_bytes[hi.saturating_sub(1)].is_ascii_alphanumeric() {
                score += 6;
            }
        } else {
            streak = 0;
        }
    }
    if ni == n_bytes.len() { Some(score) } else { None }
}

/// Filter and rank commands for `state`, prioritizing recently used items when `query` is empty.
pub fn ranked_commands(state: &CommandPaletteState) -> Vec<&'static PaletteCommand> {
    let mut scored: Vec<(i32, usize, &'static PaletteCommand)> = COMMANDS
        .iter()
        .enumerate()
        .filter(|(_, cmd)| state.studio_filter.is_none_or(|f| f == cmd.studio))
        .filter_map(|(idx, cmd)| {
            let mut score = fuzzy_score(&state.query, cmd)?;
            if let Some(rec_pos) = state.recent.iter().position(|k| k == cmd.key) {
                score += 200 - (rec_pos as i32) * 10;
            }
            Some((score, idx, cmd))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, cmd)| cmd).collect()
}

/// Intercept `Ctrl+K` / `Cmd+K` (and `Ctrl+Shift+P` everywhere) in `raw_input_hook` before studio
/// catalogs consume it, while preserving `Ctrl+K` = Add Edit when Timeline is focused in Edit mode.
pub fn handle_raw_shortcut(app: &mut EditorApp, raw_input: &mut egui::RawInput) -> bool {
    let timeline_add_edit_active = app.ui.mode == Mode::Edit
        && app.ui.focused == PanelKind::Timeline
        && app.session.active_sequence().is_some()
        && !app.command_palette.open;
    let mut toggled = false;
    let mut toggle_shelf = false;
    raw_input.events.retain(|ev| {
        if let egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } = ev {
            if *key == Key::K && modifiers.command && !modifiers.shift && !modifiers.alt && !timeline_add_edit_active {
                toggled = true;
                return false;
            }
            if *key == Key::P && modifiers.command && modifiers.shift && !modifiers.alt {
                toggled = true;
                return false;
            }
            if *key == Key::B && modifiers.command && modifiers.shift && !modifiers.alt {
                toggle_shelf = true;
                return false;
            }
        }
        true
    });
    if toggled {
        app.command_palette.toggle();
    }
    if toggle_shelf {
        app.asset_shelf.open = !app.asset_shelf.open;
    }
    toggled || toggle_shelf
}

fn spawn_studio_item(app: &mut EditorApp, engine_cmd: &str, mode: Mode) {
    if !app.project_open() {
        app.status("Open or create a project first.");
        return;
    }
    match app.session.execute(engine_cmd, serde_json::json!({})) {
        Ok(res) => {
            if mode == Mode::Motion
                && let Some(comp) = res.get("comp").and_then(Value::as_u64)
            {
                app.pending_motion_comp = Some(comp);
            } else if mode == Mode::Photo
                && let Some(item) = res.get("item").and_then(Value::as_u64)
            {
                app.pending_photo_doc = Some(cocut_project::ItemId(item));
            } else if mode == Mode::Vector
                && let Some(item) = res.get("item").and_then(Value::as_u64)
            {
                app.pending_vector_doc = Some(cocut_project::ItemId(item));
            }
            app.set_mode(mode);
        }
        Err(e) => app.status(e.to_string()),
    }
}

/// Execute a chosen palette command against `EditorApp`.
pub fn execute(app: &mut EditorApp, ctx: &egui::Context, cmd: &PaletteCommand) {
    app.command_palette.record_recent(cmd.key);
    app.command_palette.close();
    match cmd.action {
        PaletteAction::SwitchMode(mode) => {
            if mode == Mode::Home || app.project_open() {
                app.set_mode(mode);
            } else {
                app.status("Open or create a project first to enter a studio.");
            }
        }
        PaletteAction::EditMenu(id) => {
            if let Err(e) = crate::menus::invoke(app, ctx, id, serde_json::json!({})) {
                app.status(e);
            }
        }
        PaletteAction::EditTool(tool) => {
            if app.project_open() {
                app.set_mode(Mode::Edit);
                app.ui.tool = tool;
                app.status(format!("Edit tool: {}", tool.label()));
            } else {
                app.status("Open or create a project first.");
            }
        }
        PaletteAction::EditPanel(panel) => {
            if app.project_open() {
                app.set_mode(Mode::Edit);
                app.show_panel(panel);
            } else {
                app.status("Open or create a project first.");
            }
        }
        PaletteAction::EditEngine { id, params_json } => {
            if !app.project_open() {
                app.status("Open or create a project first.");
                return;
            }
            app.set_mode(Mode::Edit);
            let params: Value = serde_json::from_str(params_json).unwrap_or_else(|_| serde_json::json!({}));
            match app.session.execute(id, params) {
                Ok(_) => app.status(format!("Ran: {}", cmd.title)),
                Err(e) => app.status(format!("{}: {e}", cmd.title)),
            }
        }
        PaletteAction::StudioCommand { mode, id, params_json } => {
            if !app.project_open() {
                app.status("Open or create a project first.");
                return;
            }
            app.set_mode(mode);
            let params: Value = serde_json::from_str(params_json).unwrap_or_else(|_| serde_json::json!({}));
            app.pending_studio_command = Some((mode, id.to_owned(), params));
            app.status(format!("{} -> {}", cmd.studio.label(), cmd.title));
            ctx.request_repaint();
        }
        PaletteAction::NewStudioItem { cmd: engine_cmd, mode } => spawn_studio_item(app, engine_cmd, mode),
        PaletteAction::ToggleAssetShelf => app.asset_shelf.open = !app.asset_shelf.open,
        PaletteAction::OpenMoodboard => {
            app.asset_shelf.open = true;
            app.asset_shelf.tab = ShelfTab::Moodboard;
        }
        PaletteAction::SetTheme(saved) => {
            crate::panels::settings::set_theme(app, ctx, saved);
            app.status(format!("Theme: {}", cmd.title));
        }
        PaletteAction::OpenSettings(page) => {
            if let Err(e) = crate::panels::settings::open(app, page) {
                app.status(e);
            }
        }
        PaletteAction::StatusHint(msg) => app.status(msg),
    }
}

/// Draw the Universal Command Palette modal overlay when open.
pub fn show(app: &mut EditorApp, ctx: &egui::Context) {
    if !app.command_palette.open {
        return;
    }
    let colors = PaletteColors::for_mode(crate::appearance::is_dark(app, ctx));
    let screen = ctx.content_rect();
    let results = ranked_commands(&app.command_palette);
    let count = results.len();
    if count > 0 && app.command_palette.selected >= count {
        app.command_palette.selected = count - 1;
    }

    let (close_now, run_selected) = handle_modal_keys(app, ctx, count);
    if close_now {
        app.command_palette.close();
        return;
    }
    let mut chosen: Option<&'static PaletteCommand> = if run_selected { results.get(app.command_palette.selected).copied() } else { None };

    // Dimmed backdrop (clicking outside closes palette).
    egui::Area::new(egui::Id::new("cocut.command_palette.backdrop"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            let veil = if colors.dark { Color32::from_black_alpha(125) } else { Color32::from_black_alpha(65) };
            ui.painter().rect_filled(rect, 0.0, veil);
            if resp.clicked() {
                app.command_palette.close();
            }
        });
    if !app.command_palette.open {
        return;
    }

    let palette_w = (screen.width() - 48.0).clamp(360.0, 660.0);
    let palette_h = (screen.height() - 120.0).clamp(260.0, 480.0);
    let origin = egui::pos2(screen.center().x - palette_w * 0.5, (screen.top() + 68.0).min(screen.bottom() - palette_h - 16.0).max(screen.top() + 16.0));

    egui::Area::new(egui::Id::new("cocut.command_palette.window"))
        .order(Order::Foreground)
        .fixed_pos(origin)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(colors.bg)
                .stroke(Stroke::new(1.0, colors.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(0))
                .show(ui, |ui| {
                    ui.set_width(palette_w);
                    ui.set_max_height(palette_h);
                    draw_palette_header(app, ui, palette_w, colors);
                    let div = ui.allocate_exact_size(vec2(palette_w, 1.0), Sense::hover()).0;
                    ui.painter().rect_filled(div, 0.0, colors.border);
                    if let Some(hit) = draw_palette_list(app, ui, &results, palette_w, palette_h, colors) {
                        chosen = Some(hit);
                    }
                    let fdiv = ui.allocate_exact_size(vec2(palette_w, 1.0), Sense::hover()).0;
                    ui.painter().rect_filled(fdiv, 0.0, colors.border);
                    draw_palette_footer(ui, results.len(), colors);
                });
        });

    if let Some(cmd) = chosen {
        execute(app, ctx, cmd);
    }
}

fn handle_modal_keys(app: &mut EditorApp, ctx: &egui::Context, count: usize) -> (bool, bool) {
    let mut close_now = false;
    let mut run_selected = false;
    ctx.input_mut(|i| {
        if i.consume_key(Modifiers::NONE, Key::Escape) {
            close_now = true;
        }
        if count > 0 && i.consume_key(Modifiers::NONE, Key::ArrowDown) {
            app.command_palette.selected = (app.command_palette.selected + 1) % count;
            app.command_palette.scroll_to_selected = true;
        }
        if count > 0 && i.consume_key(Modifiers::NONE, Key::ArrowUp) {
            app.command_palette.selected = if app.command_palette.selected == 0 { count - 1 } else { app.command_palette.selected - 1 };
            app.command_palette.scroll_to_selected = true;
        }
        if count > 0 && i.consume_key(Modifiers::NONE, Key::Enter) {
            run_selected = true;
        }
    });
    (close_now, run_selected)
}

fn draw_palette_header(app: &mut EditorApp, ui: &mut egui::Ui, palette_w: f32, colors: PaletteColors) {
    egui::Frame::new()
        .fill(colors.header_bg)
        .corner_radius(CornerRadius { nw: 10, ne: 10, sw: 0, se: 0 })
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Search").size(12.0).color(colors.muted));
                let edit = egui::TextEdit::singleline(&mut app.command_palette.query)
                    .hint_text("Type a tool, effect, or action across Edit, Motion, Photo, Vector, Develop...")
                    .frame(egui::Frame::NONE)
                    .desired_width((palette_w - 130.0).max(160.0))
                    .font(FontId::proportional(14.0))
                    .text_color(colors.ink);
                let resp = ui.add(edit);
                if app.command_palette.focus_input {
                    resp.request_focus();
                    app.command_palette.focus_input = false;
                }
                if resp.changed() {
                    app.command_palette.selected = 0;
                }
                if !app.command_palette.query.is_empty() && ui.small_button("Clear").clicked() {
                    app.command_palette.query.clear();
                    app.command_palette.selected = 0;
                }
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                if filter_chip(ui, "All", app.command_palette.studio_filter.is_none(), colors.dark) {
                    app.command_palette.studio_filter = None;
                    app.command_palette.selected = 0;
                }
                for studio in StudioBadge::ALL {
                    let active = app.command_palette.studio_filter == Some(studio);
                    if filter_chip(ui, studio.label(), active, colors.dark) {
                        app.command_palette.studio_filter = if active { None } else { Some(studio) };
                        app.command_palette.selected = 0;
                    }
                }
            });
        });
}

fn draw_palette_list(
    app: &mut EditorApp,
    ui: &mut egui::Ui,
    results: &[&'static PaletteCommand],
    palette_w: f32,
    palette_h: f32,
    colors: PaletteColors,
) -> Option<&'static PaletteCommand> {
    let mut clicked_cmd = None;
    let list_h = (palette_h - 118.0).max(120.0);
    egui::ScrollArea::vertical().max_height(list_h).auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(4.0);
        if results.is_empty() {
            ui.allocate_ui_with_layout(vec2(palette_w, 80.0), Layout::centered_and_justified(egui::Direction::TopDown), |ui| {
                ui.label(RichText::new("No matching commands across the studios.").size(13.0).color(colors.muted));
            });
        } else {
            for (idx, cmd) in results.iter().enumerate() {
                if draw_palette_row(app, ui, idx, cmd, palette_w, colors) {
                    clicked_cmd = Some(*cmd);
                }
            }
        }
        ui.add_space(4.0);
    });
    clicked_cmd
}

fn draw_palette_row(
    app: &mut EditorApp,
    ui: &mut egui::Ui,
    idx: usize,
    cmd: &PaletteCommand,
    palette_w: f32,
    colors: PaletteColors,
) -> bool {
    let is_sel = idx == app.command_palette.selected;
    let (outer_rect, _) = ui.allocate_exact_size(vec2(palette_w, 44.0), Sense::hover());
    let rect = outer_rect.shrink2(vec2(8.0, 0.0));
    let resp = ui.interact(rect, ui.id().with(("cocut_cmd_row", idx)), Sense::click());
    if is_sel && app.command_palette.scroll_to_selected {
        ui.scroll_to_rect(rect, None);
        app.command_palette.scroll_to_selected = false;
    }
    if resp.hovered() {
        app.command_palette.selected = idx;
    }
    let fill = if is_sel {
        colors.row_sel
    } else if resp.hovered() {
        colors.row_hover
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    }
    if is_sel {
        ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, colors.border), StrokeKind::Inside);
    }

    let inner = rect.shrink2(vec2(10.0, 4.0));
    let clip = rect.intersect(ui.clip_rect());

    // Studio badge pill (left)
    let (pill_bg, pill_fg) = cmd.studio.colors(colors.dark);
    let badge_rect = egui::Rect::from_min_size(egui::pos2(inner.left(), inner.center().y - 10.0), vec2(58.0, 20.0));
    let painter = ui.painter().with_clip_rect(clip);
    painter.rect_filled(badge_rect, CornerRadius::same(4), pill_bg);
    painter.text(badge_rect.center(), egui::Align2::CENTER_CENTER, cmd.studio.tag(), FontId::monospace(9.5), pill_fg);

    // Optional right-aligned shortcut keycap (measured first so text never collides with it)
    let mut text_right = inner.right();
    if !cmd.shortcut.is_empty() {
        let key_galley = painter.layout_no_wrap(cmd.shortcut.to_owned(), FontId::monospace(10.5), colors.muted);
        let cap_w = key_galley.size().x + 12.0;
        let cap_h = key_galley.size().y + 4.0;
        let cap_rect = egui::Rect::from_min_size(egui::pos2(inner.right() - cap_w, inner.center().y - cap_h * 0.5), vec2(cap_w, cap_h));
        painter.rect_filled(cap_rect, CornerRadius::same(4), colors.keycap_bg);
        painter.rect_stroke(cap_rect, CornerRadius::same(4), Stroke::new(1.0, colors.border), StrokeKind::Inside);
        painter.galley(egui::pos2(cap_rect.left() + 6.0, cap_rect.top() + 2.0), key_galley, colors.muted);
        text_right = (cap_rect.left() - 10.0).max(badge_rect.right() + 8.0);
    }

    // Clipped title + 1-line hint column
    let text_left = badge_rect.right() + 10.0;
    let text_clip = egui::Rect::from_min_max(egui::pos2(text_left, inner.top()), egui::pos2(text_right.max(text_left), inner.bottom())).intersect(clip);
    let text_painter = ui.painter().with_clip_rect(text_clip);
    text_painter.text(egui::pos2(text_left, inner.top() + 9.0), egui::Align2::LEFT_CENTER, cmd.title, FontId::proportional(12.5), colors.ink);
    text_painter.text(egui::pos2(text_left, inner.bottom() - 8.0), egui::Align2::LEFT_CENTER, cmd.hint, FontId::proportional(11.0), colors.muted);

    resp.clicked()
}

fn draw_palette_footer(ui: &mut egui::Ui, count: usize, colors: PaletteColors) {
    egui::Frame::new()
        .fill(colors.header_bg)
        .corner_radius(CornerRadius { nw: 0, ne: 0, sw: 10, se: 10 })
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{count} commands")).size(11.0).color(colors.muted));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new("Up/Down Navigate   Enter Run   Esc Close").size(11.0).color(colors.muted));
                });
            });
        });
}

fn filter_chip(ui: &mut egui::Ui, label: &str, active: bool, dark: bool) -> bool {
    let fill = if active {
        if dark { Color32::from_rgb(0x36, 0x45, 0x5c) } else { Color32::from_rgb(0xd4, 0xe2, 0xf5) }
    } else if dark {
        Color32::from_rgb(0x28, 0x2b, 0x33)
    } else {
        Color32::from_rgb(0xe6, 0xe9, 0xf0)
    };
    let fg = if active {
        if dark { Color32::from_rgb(0xf0, 0xf4, 0xfa) } else { Color32::from_rgb(0x14, 0x35, 0x5c) }
    } else if dark {
        Color32::from_rgb(0xb4, 0xba, 0xc6)
    } else {
        Color32::from_rgb(0x46, 0x4d, 0x59)
    };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(11.0), fg);
    let size = Vec2::new(galley.size().x + 14.0, 21.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let bg = if resp.hovered() && !active {
        if dark { Color32::from_rgb(0x30, 0x34, 0x3f) } else { Color32::from_rgb(0xdc, 0xe0, 0xe9) }
    } else {
        fill
    };
    ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
    ui.painter().galley(
        egui::pos2(rect.center().x - galley.size().x * 0.5, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    resp.clicked()
}

/// Compact header search pill button that opens the Universal Command Palette.
pub fn header_pill(app: &mut EditorApp, ui: &mut egui::Ui) {
    let dark = crate::appearance::is_dark(app, ui.ctx());
    let bg = if dark { Color32::from_rgb(0x25, 0x28, 0x30) } else { Color32::from_rgb(0xe8, 0xeb, 0xf1) };
    let bg_hover = if dark { Color32::from_rgb(0x2e, 0x32, 0x3c) } else { Color32::from_rgb(0xdd, 0xe2, 0xec) };
    let border = if dark { Color32::from_rgb(0x38, 0x3c, 0x48) } else { Color32::from_rgb(0xc8, 0xce, 0xda) };
    let fg = if dark { Color32::from_rgb(0xb8, 0xbf, 0xcc) } else { Color32::from_rgb(0x42, 0x48, 0x54) };
    let key_fg = if dark { Color32::from_rgb(0x88, 0x90, 0xa0) } else { Color32::from_rgb(0x63, 0x6b, 0x7a) };

    let (rect, resp) = ui.allocate_exact_size(vec2(126.0, 22.0), Sense::click());
    let fill = if resp.hovered() || app.command_palette.open { bg_hover } else { bg };
    ui.painter().rect_filled(rect, CornerRadius::same(11), fill);
    ui.painter().rect_stroke(rect, CornerRadius::same(11), Stroke::new(1.0, border), StrokeKind::Inside);
    ui.painter().text(egui::pos2(rect.left() + 10.0, rect.center().y), egui::Align2::LEFT_CENTER, "Commands...", FontId::proportional(11.0), fg);
    let badge = if cfg!(target_os = "macos") { "Cmd+K" } else { "Ctrl+K" };
    ui.painter().text(egui::pos2(rect.right() - 8.0, rect.center().y), egui::Align2::RIGHT_CENTER, badge, FontId::monospace(9.5), key_fg);
    if resp.on_hover_text("Universal Command Palette across all studios (Ctrl+K / Ctrl+Shift+P)").clicked() {
        app.command_palette.toggle();
    }
}

#[cfg(test)]
mod tests {
    use super::{COMMANDS, CommandPaletteState, StudioBadge, ranked_commands};

    #[test]
    fn catalog_covers_all_five_studios_and_suite() {
        for badge in StudioBadge::ALL {
            assert!(COMMANDS.iter().any(|c| c.studio == badge), "missing palette commands for studio {:?}", badge);
        }
        let mut seen = std::collections::HashSet::new();
        for cmd in COMMANDS {
            assert!(seen.insert(cmd.key), "duplicate command key: {}", cmd.key);
            assert!(!cmd.title.trim().is_empty());
            assert!(!cmd.hint.trim().is_empty());
        }
    }

    #[test]
    fn fuzzy_search_finds_cross_studio_pro_tools() {
        let mut st = CommandPaletteState { query: "halation".into(), ..Default::default() };
        let hits = ranked_commands(&st);
        assert!(hits.iter().any(|c| c.key == "develop.film_halation"));
        assert!(hits.iter().any(|c| c.key == "motion.optical_halation"));

        st.query = "3d camera".into();
        let hits = ranked_commands(&st);
        assert!(hits.iter().any(|c| c.studio == StudioBadge::Photo));

        st.query = "shape builder".into();
        let hits = ranked_commands(&st);
        assert_eq!(hits[0].studio, StudioBadge::Vector);

        st.query = "lufs".into();
        let hits = ranked_commands(&st);
        assert_eq!(hits[0].key, "edit.audio_master");
    }

    #[test]
    fn studio_filter_narrows_results_cleanly() {
        let st = CommandPaletteState { studio_filter: Some(StudioBadge::Develop), ..Default::default() };
        let hits = ranked_commands(&st);
        assert!(hits.len() >= 10);
        assert!(hits.iter().all(|c| c.studio == StudioBadge::Develop));
    }

    #[test]
    fn recent_commands_promote_to_top_when_query_empty() {
        let mut st = CommandPaletteState::default();
        st.record_recent("vector.tool.pen");
        let hits = ranked_commands(&st);
        assert_eq!(hits[0].key, "vector.tool.pen");
    }
}
