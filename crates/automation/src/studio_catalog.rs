//! Unified 5-Studio Pro Tools catalog and `mods/` / `mods/custom-fx/` workshop helpers
//! exposed directly through CoCut's MCP server (`tools/list` and `initialize` instructions).

use std::path::PathBuf;
use std::time::Duration;

use cocut_craft::{
    AutonomousCutLoop, BurstJobKind, BurstJobRequest, CameraMovePreset, CinemaCameraRig,
    ColabGpuBurstClient, CopyNinjaExtractor, CreationTimelapseRecorder, CrossStudioMacro,
    CutCandidateMetrics, GhostCloakEngine, GpuTier, LensProfile, LightKind, MasterSceneSpec,
    MultiFormatRedirector, MultiverseTree, ProjectHealthInput, ProjectHealthInspector, RgbaFrame,
    StarterTemplateCatalog, StudioLight, StudioLightingDesk, TactileCue, TactileProfile,
    TactileSoundEngine, TimelapseConfig, VisualDnaCloner, WalkieSessionSnapshot,
    WalkieTalkieDirector, WipeStyle, kelvin_to_linear_rgb, render_before_after_wipe,
};
use cocut_export::hw_accel::{EncodeSpeedProfile, HwDeviceCapabilities, MultiDeliverablePlan};
use cocut_format::crash_shield::SnapshotTimeMachine;
use cocut_mods::{
    CORE_VERSION, CustomFxKind, DeltaManifest, FileAssocSpec, ModKind, ModRegistry, ModStoreCatalog,
    compute_delta, generate_file_assoc_bundle,
};
use cocut_perf::{
    DEFAULT_LOOKAHEAD_SECONDS, DEFAULT_MEMORY_CEILING_BYTES, IdleStudioGovernor, LookaheadConfig,
    LookaheadPreWarmer, TARGET_FRAME_BUDGET_US, TILE_SIZE,
};
use serde_json::{Value, json};

use crate::AutomationError;

/// Maximum custom-fx file payload accepted over MCP (4 MiB).
const MAX_CUSTOM_FX_BYTES: usize = 4 * 1024 * 1024;

/// Metadata for one pro Creative Suite tool discoverable via `studio_pro_tools` and `Ctrl+K`.
#[derive(Clone, Copy, Debug)]
pub struct ProToolDescriptor {
    pub studio: &'static str,
    pub command_id: &'static str,
    pub mcp_dispatch: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub summary: &'static str,
}

/// Complete catalog of all 60 v0.28 studio-level power tools across CoCut's 5 studios,
/// plus the 3 `mods/` & `mods/custom-fx/` hot-reload workshop commands.
pub const PRO_STUDIO_TOOLS: &[ProToolDescriptor] = &[
    // ---- Video / Edit Studio (14 commands via `command_run`) ----
    ProToolDescriptor {
        studio: "edit",
        command_id: "edit.beatSyncDetect",
        mcp_dispatch: "command_run",
        name: "Beat-Sync Auto-Cut & Transient Snap",
        category: "Audio / Rhythm",
        summary: "Spectral-flux onset detection, BPM estimation, downbeats, auto-cut points, and speed-ramp beat hits.",
    },
    ProToolDescriptor {
        studio: "edit",
        command_id: "edit.kineticCaptions",
        mcp_dispatch: "command_run",
        name: "Pro Kinetic Captions",
        category: "Captions / Typography",
        summary: "Word-level animated captions (HormoziPop, KaraokeHighlight, BounceSlide, NeonGlow, CleanMinimal) with 9:16 safe-zone clamping.",
    },
    ProToolDescriptor {
        studio: "edit",
        command_id: "edit.autoReframe",
        mcp_dispatch: "command_run",
        name: "Smart Auto-Reframe",
        category: "Framing / Social",
        summary: "Saliency + motion-centroid subject tracking with critically-damped spring pan keyframes for 16:9, 9:16, 1:1, and 4:5.",
    },
    ProToolDescriptor {
        studio: "edit",
        command_id: "edit.audioMaster",
        mcp_dispatch: "command_run",
        name: "Broadcast Audio Mastering Rack",
        category: "Audio / Mastering",
        summary: "Voice isolation gate, split-band de-esser, 3-band EQ, soft-knee compressor, and BS.1770/EBU R128 -14/-16/-23 LUFS normalization.",
    },
    ProToolDescriptor {
        studio: "edit",
        command_id: "edit.autoDuck",
        mcp_dispatch: "command_run",
        name: "Sidechain Auto-Ducking",
        category: "Audio / Mixing",
        summary: "Speech-driven sidechain envelope follower that smoothly ducks background music tracks.",
    },
    ProToolDescriptor {
        studio: "edit",
        command_id: "edit.removeSilence",
        mcp_dispatch: "command_run",
        name: "Magnetic Silence Remover",
        category: "Editing / Jump-Cut",
        summary: "Streaming RMS + zero-crossing speech detector with breath padding for instant ripple jump-cuts.",
    },
    ProToolDescriptor {
        studio: "edit",
        command_id: "edit.addAdjustmentLayer",
        mcp_dispatch: "command_run",
        name: "Timeline Adjustment Layer",
        category: "Color / Compositing",
        summary: "Non-destructive timeline adjustment layer stack for exposure, contrast, saturation, temperature, tint, and vignette.",
    },
    ProToolDescriptor {
        studio: "edit",
        command_id: "edit.applyTransition",
        mcp_dispatch: "command_run",
        name: "Pro Transition Pack",
        category: "Transitions",
        summary: "High-speed WhipPan, ZoomBlur, LumaMatte, FilmBurn, GlitchSlice, and CrossDissolve transitions.",
    },
    ProToolDescriptor {
        studio: "edit",
        command_id: "edit.screenStudioPolish",
        mcp_dispatch: "command_run",
        name: "Screen-Recording Polish",
        category: "Screen Capture",
        summary: "Cursor-cluster spring auto-zoom, rounded corners, soft drop shadow, wallpaper backdrop, and expanding click-ripple rings.",
    },
    ProToolDescriptor {
        studio: "edit",
        command_id: "edit.proxyGenerate",
        mcp_dispatch: "command_run",
        name: "Auto-Proxy 1/4-Res Generator",
        category: "Performance / Proxies",
        summary: "Maps heavy 4K+ clips to fast-scrubbing 1/4-res or 1/2-res playback proxies and swaps back to originals on export.",
    },
    ProToolDescriptor {
        studio: "edit",
        command_id: "edit.multicamSync",
        mcp_dispatch: "command_run",
        name: "Multi-Cam Audio Auto-Sync",
        category: "Multi-Cam",
        summary: "Decimated waveform cross-correlation syncing 2-4 camera angles plus live 1/2/3/4 angle switch events.",
    },
    ProToolDescriptor {
        studio: "edit",
        command_id: "edit.shotMatch",
        mcp_dispatch: "command_run",
        name: "Real-Time Scopes & Auto Shot Match",
        category: "Color / Scopes",
        summary: "Waveform, RGB Parade, Vectorscope with I-line skin-tone check, and Reinhard CIE Lab color transfer.",
    },
    ProToolDescriptor {
        studio: "edit",
        command_id: "edit.createCompoundClip",
        mcp_dispatch: "command_run",
        name: "Create Compound Clip",
        category: "Organization",
        summary: "Bundles multiple timeline clips into a reusable compound clip container.",
    },
    ProToolDescriptor {
        studio: "edit",
        command_id: "edit.saveTemplate",
        mcp_dispatch: "command_run",
        name: "Save Reusable Edit Template",
        category: "Templates",
        summary: "Saves reusable edit presets/templates with category, description, and tags.",
    },
    // ---- Motion / 3D Studio (11 commands via `motion_execute`) ----
    ProToolDescriptor {
        studio: "motion",
        command_id: "vfx.extrude3d",
        mcp_dispatch: "motion_execute",
        name: "True 3D Extruded Text & Logos",
        category: "3D / Geometry",
        summary: "Beveled 3D meshes from 2D contours with metallic/glass/matte/gold software-PBR lighting and depth-buffered rasterization.",
    },
    ProToolDescriptor {
        studio: "motion",
        command_id: "vfx.particles",
        mcp_dispatch: "motion_execute",
        name: "Particle & Physics Simulator",
        category: "Simulation / VFX",
        summary: "Deterministic Sparks, Smoke, Embers, Confetti, Rain, and Snow with curl-noise wind, floor bounce, motion blur, and low-spec budgets.",
    },
    ProToolDescriptor {
        studio: "motion",
        command_id: "track.planarCornerPin",
        mcp_dispatch: "motion_execute",
        name: "2D/Planar Corner-Pin Tracker",
        category: "Tracking / Matchmove",
        summary: "Multi-scale Lucas-Kanade feature tracker + DLT 3x3 homography corner-pin solver for pinning graphics onto moving surfaces.",
    },
    ProToolDescriptor {
        studio: "motion",
        command_id: "rig.puppetMesh",
        mcp_dispatch: "motion_execute",
        name: "Puppet Mesh Animation Rig",
        category: "Rigging / Deform",
        summary: "Triangular cage mesh with handle pins and Wave, Breathe, SquashStretch, or Pendulum drivers.",
    },
    ProToolDescriptor {
        studio: "motion",
        command_id: "vfx.opticalHalation",
        mcp_dispatch: "motion_execute",
        name: "Optical Lens Flares, 35mm Halation & Glow",
        category: "Lighting / Optical",
        summary: "Multi-octave bloom, red-emulsion 35mm film halation, horizontal anamorphic streaks, chromatic dispersion, and iris flares.",
    },
    ProToolDescriptor {
        studio: "motion",
        command_id: "template.dataMotion",
        mcp_dispatch: "motion_execute",
        name: "Data-Driven Motion Templates",
        category: "Infographics",
        summary: "Animated stat counters, bar/line/area charts, trim-path map routes, and auto-sizing pinned callout pointers.",
    },
    ProToolDescriptor {
        studio: "motion",
        command_id: "audio.reactiveDriver",
        mcp_dispatch: "motion_execute",
        name: "Audio-Reactive Spectrum & Beat Driver",
        category: "Audio-Reactive",
        summary: "Pure-Rust FFT/Goertzel Sub-Bass/Bass/Mid/Treble band drivers with attack/release smoothing and bars/waveform/radial visualizers.",
    },
    ProToolDescriptor {
        studio: "motion",
        command_id: "key.chromaDespill",
        mcp_dispatch: "motion_execute",
        name: "Broadcast Chroma / Luma / Difference Keyer",
        category: "Keying / Matte",
        summary: "Green/blue/custom YCbCr keyer with luminance-preserving despill, choke/grow, feathering, and garbage mattes.",
    },
    ProToolDescriptor {
        studio: "motion",
        command_id: "motion.sketchPath",
        mcp_dispatch: "motion_execute",
        name: "Motion Sketch Path Recorder",
        category: "Animation / Paths",
        summary: "Ramer-Douglas-Peucker simplification + Catmull-Rom smooth spline keyframes with auto-orient tangent rotation.",
    },
    ProToolDescriptor {
        studio: "motion",
        command_id: "vfx.glitchCrt",
        mcp_dispatch: "motion_execute",
        name: "Glitch, CRT, VHS & Pixel-Sort Pack",
        category: "Stylize",
        summary: "Procedural CRT curvature/scanlines, VHS tracking jitter, RGB split, threshold pixel-sorting, halftone, and luma displacement.",
    },
    ProToolDescriptor {
        studio: "motion",
        command_id: "shape.smartMorph",
        mcp_dispatch: "motion_execute",
        name: "Smart Shape-to-Shape Path Morphing",
        category: "Shapes / Morph",
        summary: "Arc-length resampling, cyclic minimum-twist vertex alignment, and spring-eased Bezier/polyline morphing.",
    },
    // ---- Photo / Design Studio (12 commands via `photo_execute`) ----
    ProToolDescriptor {
        studio: "photo",
        command_id: "photo.mockup3d",
        mcp_dispatch: "photo_execute",
        name: "3D Surface & Product Mockup Warp",
        category: "3D / Mockups",
        summary: "Wraps layers onto cylinders, curved displays, box packaging, phone/laptop frames, and cloth height maps with specular sheen and ground shadow.",
    },
    ProToolDescriptor {
        studio: "photo",
        command_id: "photo.subjectCutout",
        mcp_dispatch: "photo_execute",
        name: "One-Click Subject Cutout & Hair Refine",
        category: "Masking / Cutout",
        summary: "Border-contrast segmentation, FG/BG trimap guided-filter hair refinement, fringe decontamination, and behind-subject rim-light.",
    },
    ProToolDescriptor {
        studio: "photo",
        command_id: "photo.frequencySeparate",
        mcp_dispatch: "photo_execute",
        name: "Frequency Separation",
        category: "Retouching",
        summary: "1-click Linear-Light low-frequency tone and high-frequency detail split with lossless round-trip recombination.",
    },
    ProToolDescriptor {
        studio: "photo",
        command_id: "photo.healPatch",
        mcp_dispatch: "photo_execute",
        name: "Fast Patch & Content-Aware Healing",
        category: "Retouching",
        summary: "Multi-ring and Gauss-Seidel SOR Poisson-guided blemish and patch healing.",
    },
    ProToolDescriptor {
        studio: "photo",
        command_id: "photo.layerStyles",
        mcp_dispatch: "photo_execute",
        name: "Non-Destructive Layer Styles Stack",
        category: "Styles / Effects",
        summary: "EDT Bevel & Emboss, Multi-Stroke outlines, Inner/Outer Glow, Long 3D Drop Shadow, Glassmorphism blur, and Halftone/Risograph.",
    },
    ProToolDescriptor {
        studio: "photo",
        command_id: "photo.thumbnailPop",
        mcp_dispatch: "photo_execute",
        name: "Thumbnail & Poster Builder",
        category: "Social / Design",
        summary: "YouTube/Shorts/Square presets, safe-zone & rule-of-thirds guides, subject rim-light pop, and high-CTR title styling.",
    },
    ProToolDescriptor {
        studio: "photo",
        command_id: "photo.planSlices",
        mcp_dispatch: "photo_execute",
        name: "Multi-Format Slice & Batch Export Planner",
        category: "Export / Slices",
        summary: "1x/2x/3x and social-crop slice planner for PNG, WebP, JXL, AVIF, and JPEG with size estimates.",
    },
    ProToolDescriptor {
        studio: "photo",
        command_id: "photo.liquify",
        mcp_dispatch: "photo_execute",
        name: "Liquify & Interactive Warp Mesh",
        category: "Distort / Warp",
        summary: "Real-time Push, Bloat, Pucker, Twirl, and Reconstruct displacement brushes plus Coons/bilinear grid mesh warp.",
    },
    ProToolDescriptor {
        studio: "photo",
        command_id: "photo.vanishingPointStamp",
        mcp_dispatch: "photo_execute",
        name: "Vanishing-Point Perspective Plane Painting",
        category: "Perspective",
        summary: "1-, 2-, and 3-point perspective quad homography for stamping, cloning, and painting graphics onto tilted surfaces.",
    },
    ProToolDescriptor {
        studio: "photo",
        command_id: "photo.proceduralMaterial",
        mcp_dispatch: "photo_execute",
        name: "Procedural Studio Materials & Textures",
        category: "Materials",
        summary: "Zero-download Brushed Metal, Liquid Chrome, Holographic Foil, Crumpled Paper, Plastic Wrap, Bayer/Floyd-Steinberg Dither, and Film Grain.",
    },
    ProToolDescriptor {
        studio: "photo",
        command_id: "photo.gradientMap",
        mcp_dispatch: "photo_execute",
        name: "Gradient Maps, Duotone & Split-Tone Lab",
        category: "Color / Grading",
        summary: "256-LUT luminance-to-color remapper with neon/cyberpunk/editorial duotone presets and Highlights/Shadows split-tone.",
    },
    ProToolDescriptor {
        studio: "photo",
        command_id: "photo.paletteAndContrast",
        mcp_dispatch: "photo_execute",
        name: "Palette Extractor, WCAG Contrast & 4-Up Board",
        category: "Color / Accessibility",
        summary: "6-color median-cut/k-means palette extractor, W3C WCAG 2.1 AA/AAA contrast checker, and 4-up variation board.",
    },
    // ---- Vector / Illustration Studio (11 commands via `vector_execute`) ----
    ProToolDescriptor {
        studio: "vector",
        command_id: "vector.shapeBuilder",
        mcp_dispatch: "vector_execute",
        name: "Live Shape Builder",
        category: "Paths / Booleans",
        summary: "Planar intersection subdivision + region labeling supporting swipe-merge union and swipe-subtract punch-out.",
    },
    ProToolDescriptor {
        studio: "vector",
        command_id: "vector.3dInflateExtrude",
        mcp_dispatch: "vector_execute",
        name: "Live 3D Inflate, Extrude & Revolve",
        category: "3D Vector",
        summary: "Turns 2D contours into shaded 3D extruded badges, puffy inflated icons, or lathe-revolved silhouettes with Motion3D handoff.",
    },
    ProToolDescriptor {
        studio: "vector",
        command_id: "vector.meshGradient",
        mcp_dispatch: "vector_execute",
        name: "Freeform & Mesh Gradients",
        category: "Fills / Color",
        summary: "Coons-patch NxM color mesh and scattered RBF freeform color-pin gradient solver.",
    },
    ProToolDescriptor {
        studio: "vector",
        command_id: "vector.symmetryPattern",
        mcp_dispatch: "vector_execute",
        name: "Symmetry, Radial Repeat & Pattern Studio",
        category: "Patterns",
        summary: "1-16 axis kaleidoscope/radial mirroring and seamless Grid/Brick/Hex tileable SVG pattern generator.",
    },
    ProToolDescriptor {
        studio: "vector",
        command_id: "vector.envelopeWarp",
        mcp_dispatch: "vector_execute",
        name: "Variable Font Axes & Envelope Warp",
        category: "Typography / Warp",
        summary: "Variable font weight/width/slant/optical-size model + Arc, Flag, Wave, Bulge, Fish, and PerspectiveQuad envelope deformations.",
    },
    ProToolDescriptor {
        studio: "vector",
        command_id: "vector.harmonyRecolor",
        mcp_dispatch: "vector_execute",
        name: "Color Harmony Wheel & Full Recolor",
        category: "Brand / Color",
        summary: "OKLCH/HSL 6-rule harmony wheel + luminance-preserving full-illustration recoloring.",
    },
    ProToolDescriptor {
        studio: "vector",
        command_id: "vector.autoLayout",
        mcp_dispatch: "vector_execute",
        name: "Auto-Layout Frames & Responsive Constraints",
        category: "UI / Layout",
        summary: "O(N) Flexbox-style horizontal/vertical container solver with Hug/Fill/Fixed sizing, gap, padding, and constraints.",
    },
    ProToolDescriptor {
        studio: "vector",
        command_id: "vector.componentSync",
        mcp_dispatch: "vector_execute",
        name: "Master Components & Live Variants",
        category: "Design Systems",
        summary: "Master symbol table with multi-axis variants, live instance propagation, and per-instance overrides.",
    },
    ProToolDescriptor {
        studio: "vector",
        command_id: "vector.halftoneEngrave",
        mcp_dispatch: "vector_execute",
        name: "Vector Halftone, Woodcut Engraving & Stipple",
        category: "Illustration / Print",
        summary: "Converts luminance fields into crisp scalable SVG circle halftones, variable-width woodcut ribbons, or blue-noise stipple dots.",
    },
    ProToolDescriptor {
        studio: "vector",
        command_id: "vector.isometricSnap",
        mcp_dispatch: "vector_execute",
        name: "Isometric / Axonometric Grid & Plane Snap",
        category: "Isometric / 3D",
        summary: "Exact 30-degree isometric, dimetric, and trimetric Left/Right/Top plane snapping and 3-axis grid generator.",
    },
    ProToolDescriptor {
        studio: "vector",
        command_id: "vector.taperOffsetCorners",
        mcp_dispatch: "vector_execute",
        name: "Tapered Strokes, Live Corners & Offset Paths",
        category: "Strokes / Geometry",
        summary: "Arc-length variable-width stroke profiles, per-vertex Fillet/Chamfer live corners, and stacked Miter/Round/Bevel offset outlines.",
    },
    // ---- Develop / RAW Studio (12 commands via `light_execute`) ----
    ProToolDescriptor {
        studio: "develop",
        command_id: "light.filmEmulate",
        mcp_dispatch: "light_execute",
        name: "Film Emulation & Halation Lab",
        category: "Film / Color Science",
        summary: "Portra 400, CineStill 800T, Velvia 50, Tri-X 400, and Kodachrome 64 stocks with S-curve response, silver-halide grain, and halation.",
    },
    ProToolDescriptor {
        studio: "develop",
        command_id: "light.localMask",
        mcp_dispatch: "light_execute",
        name: "Local Linear, Radial, Luma & Color Masks",
        category: "Masking",
        summary: "Composable non-destructive mask stack with feathering, invert, ruby overlay preview, and per-mask tone/color edits.",
    },
    ProToolDescriptor {
        studio: "develop",
        command_id: "light.colorWheels",
        mcp_dispatch: "light_execute",
        name: "3-Way Color Grading Wheels & RGB Calibration",
        category: "Color Grading",
        summary: "Shadows/Midtones/Highlights lift-gamma-gain wheels with balance plus white-preserving 3x3 RGB primary calibration.",
    },
    ProToolDescriptor {
        studio: "develop",
        command_id: "light.lensUprightDehaze",
        mcp_dispatch: "light_execute",
        name: "Lens Correction, CA, Auto-Upright & De-Haze",
        category: "Optics / Geometry",
        summary: "Brown-Conrady radial distortion, R/B lateral CA shift, 3x3 Upright keystone homography, and dark-channel Atmospheric De-Haze.",
    },
    ProToolDescriptor {
        studio: "develop",
        command_id: "light.exportCubeLut",
        mcp_dispatch: "light_execute",
        name: "Export .cube 3D LUT & Split Wipe",
        category: "LUTs / Cross-Studio",
        summary: "Generates standard 17^3 / 33^3 .cube 3D LUT files directly importable into Edit and Motion, plus split before/after wipes.",
    },
    ProToolDescriptor {
        studio: "develop",
        command_id: "light.importCubeLut",
        mcp_dispatch: "light_execute",
        name: "Import & Apply .cube 3D LUT",
        category: "LUTs",
        summary: "Parses .cube 3D LUT files and applies trilinear or 6-simplex tetrahedral interpolation.",
    },
    ProToolDescriptor {
        studio: "develop",
        command_id: "light.cullBatchSync",
        mcp_dispatch: "light_execute",
        name: "Rapid Culling & Batch Grade Sync",
        category: "Catalog / Workflow",
        summary: "Pick/Reject/Star (0-5)/color-label catalog culling and selective multi-photo module grade sync.",
    },
    ProToolDescriptor {
        studio: "develop",
        command_id: "light.waveletDenoise",
        mcp_dispatch: "light_execute",
        name: "Wavelet Denoise & Micro-Contrast Lab",
        category: "Detail / Noise",
        summary: "3-level a-trous YCbCr wavelet denoise separating luma/chroma noise from edges plus halo-free Structure and Clarity.",
    },
    ProToolDescriptor {
        studio: "develop",
        command_id: "light.skinProtectSculpt",
        mcp_dispatch: "light_execute",
        name: "Targeted Color Sculptor + Skin-Tone Protect",
        category: "Color / Portrait",
        summary: "8-band HSL color sculptor with automatic skin-tone hue/saturation protection weight mask.",
    },
    ProToolDescriptor {
        studio: "develop",
        command_id: "light.atmosphereRelight",
        mcp_dispatch: "light_execute",
        name: "Atmospheric Relighter",
        category: "Lighting / Atmosphere",
        summary: "Directional radial Sun Glow, Golden Hour warmth falloff, and luminance-aware atmospheric Depth Mist.",
    },
    ProToolDescriptor {
        studio: "develop",
        command_id: "light.galleryFrameExport",
        mcp_dispatch: "light_execute",
        name: "Gallery Borders, EXIF Stamp & Watermark",
        category: "Export / Presentation",
        summary: "Museum Matte, Polaroid, and 35mm Film Sprocket frames with EXIF metadata print stamp and opacity watermark.",
    },
    ProToolDescriptor {
        studio: "develop",
        command_id: "light.presetRecipeXmp",
        mcp_dispatch: "light_execute",
        name: "Preset Recipe Library & .xmp Sidecar I/O",
        category: "Presets / Interchange",
        summary: "Portable JSON + Adobe-compatible .xmp sidecar serializer/deserializer and thumbnail-strip preview helper.",
    },
    // ---- SoundForge Studio (6 commands via `cocut-mod-sound` sidecar IPC) ----
    ProToolDescriptor {
        studio: "sound",
        command_id: "sound.synthesizeFoley",
        mcp_dispatch: "mods_sidecar:sound",
        name: "Physical-Modeling Foley Synthesizer",
        category: "Sound / Physical Foley",
        summary: "12 physical materials, coupled-form modal resonators, Karplus-Strong waveguide, granular exciter, and 6 FDN/convolution rooms.",
    },
    ProToolDescriptor {
        studio: "sound",
        command_id: "sound.listRecipes",
        mcp_dispatch: "mods_sidecar:sound",
        name: "List 24 Cinema Foley Recipes",
        category: "Sound / Recipes",
        summary: "Lists all 24 procedural cinema SFX recipes (Braam, Sub-Drop, Sword Unsheath, Glass Shatter, Thunderstorm, Footsteps, etc.).",
    },
    ProToolDescriptor {
        studio: "sound",
        command_id: "sound.renderLayerStack",
        mcp_dispatch: "mods_sidecar:sound",
        name: "16-Layer Micro-Precision SFX Composer",
        category: "Sound / Layering",
        summary: "Composes up to 16 sample-accurate audio layers with cubic envelopes, pitch trajectories, formant morphing, and multi-band transient shaping.",
    },
    ProToolDescriptor {
        studio: "sound",
        command_id: "sound.exportWav",
        mcp_dispatch: "mods_sidecar:sound",
        name: "Export 24-Bit WAV + Edit Timeline Clip",
        category: "Sound / Export",
        summary: "Encodes peak-safe 24-bit/16-bit/32f RIFF WAV with TPDF dither and generates an Edit timeline audio-clip handoff.",
    },
    ProToolDescriptor {
        studio: "sound",
        command_id: "sound.renderMidiBeat",
        mcp_dispatch: "mods_sidecar:sound",
        name: "MIDI Piano Roll Synth & 16-Step Drum Machine",
        category: "Sound / Beats",
        summary: "Pure-Rust polyphonic FM/Subtractive/Wavetable synth and 16-step percussion sequencer.",
    },
    ProToolDescriptor {
        studio: "sound",
        command_id: "sound.applySpatialDoppler",
        mcp_dispatch: "mods_sidecar:sound",
        name: "3D Spatial Doppler & ITD/ILD Panner",
        category: "Sound / Spatial",
        summary: "Fractional Doppler delay, interaural time/level difference, far-ear head shadow, and distance air absorption.",
    },
    // ---- Studio 3D (12 commands via `cocut-mod-3d` sidecar IPC) ----
    ProToolDescriptor {
        studio: "3d",
        command_id: "studio3d.createPrimitive",
        mcp_dispatch: "mods_sidecar:3d",
        name: "Create 3D Mesh Primitive",
        category: "3D / Modeling",
        summary: "Creates Box, Icosphere, UvSphere, Cylinder, Torus, Plane, Cone, or ExtrudedText3D meshes.",
    },
    ProToolDescriptor {
        studio: "3d",
        command_id: "studio3d.subdivide",
        mcp_dispatch: "mods_sidecar:3d",
        name: "Catmull-Clark Subdivision",
        category: "3D / Sub-D",
        summary: "Euler-preserving Catmull-Clark subdivision surface refinement with boundary handling.",
    },
    ProToolDescriptor {
        studio: "3d",
        command_id: "studio3d.sculptStroke",
        mcp_dispatch: "mods_sidecar:3d",
        name: "BVH Clay Sculpt Stroke",
        category: "3D / Sculpting",
        summary: "BVH-accelerated Grab, Inflate, ClayStrips, Smooth, Crease, Pinch, and Flatten brushes with live X/Y/Z symmetry.",
    },
    ProToolDescriptor {
        studio: "3d",
        command_id: "studio3d.setMaterial",
        mcp_dispatch: "mods_sidecar:3d",
        name: "Set PBR Material",
        category: "3D / Materials",
        summary: "Configures Albedo, Metallic, Roughness, Emissive, Clearcoat, and Subsurface tint.",
    },
    ProToolDescriptor {
        studio: "3d",
        command_id: "studio3d.setLighting",
        mcp_dispatch: "mods_sidecar:3d",
        name: "Set Studio Lighting, HDRI & Volumetric Fog",
        category: "3D / Lighting",
        summary: "Configures Key/Fill/Rim/Spot/Area lights, 4 Studio HDRI skyboxes, volumetric depth fog, and DoF bokeh.",
    },
    ProToolDescriptor {
        studio: "3d",
        command_id: "studio3d.setCamera",
        mcp_dispatch: "mods_sidecar:3d",
        name: "Set 3D Camera Rig",
        category: "3D / Camera",
        summary: "Configures Orbit/Fly/Dolly camera pose and focal length (18-135mm).",
    },
    ProToolDescriptor {
        studio: "3d",
        command_id: "studio3d.renderPasses",
        mcp_dispatch: "mods_sidecar:3d",
        name: "Render PBR Beauty, Depth & World Normals",
        category: "3D / Render",
        summary: "Tile-based Cook-Torrance GGX + ACES Filmic renderer outputting RGBA Beauty, Linear Depth, and World Normal passes.",
    },
    ProToolDescriptor {
        studio: "3d",
        command_id: "studio3d.exportObj",
        mcp_dispatch: "mods_sidecar:3d",
        name: "Export Wavefront OBJ",
        category: "3D / Interchange",
        summary: "Exports indexed 3D meshes as standard Wavefront .obj text.",
    },
    ProToolDescriptor {
        studio: "3d",
        command_id: "studio3d.exportGlb",
        mcp_dispatch: "mods_sidecar:3d",
        name: "Export glTF 2.0 / GLB Binary",
        category: "3D / Interchange",
        summary: "Exports binary glTF 2.0 (.glb) with PBR metallic-roughness factors.",
    },
    ProToolDescriptor {
        studio: "3d",
        command_id: "studio3d.animateTurntable",
        mcp_dispatch: "mods_sidecar:3d",
        name: "Generate 360-Degree Turntable Animation",
        category: "3D / Animation",
        summary: "Generates cubic-bezier 360-degree camera/object turntable keyframe tracks.",
    },
    ProToolDescriptor {
        studio: "3d",
        command_id: "studio3d.modelingOp",
        mcp_dispatch: "mods_sidecar:3d",
        name: "3D Mesh Modeling Operation",
        category: "3D / Modeling",
        summary: "Runs Extrude, Inset, Bevel, LoopCut, SmoothNormals, Triangulate, or Transform on active mesh.",
    },
    ProToolDescriptor {
        studio: "3d",
        command_id: "studio3d.sendToStudio",
        mcp_dispatch: "mods_sidecar:3d",
        name: "Send 3D Passes to Edit, Motion or Photo",
        category: "3D / Cross-Studio",
        summary: "Packages Beauty + Depth + Normal passes directly for Edit, Motion, or Photo.",
    },
    // ---- Animate 2D Studio (9 commands via `cocut-mod-anim2d` sidecar IPC) ----
    ProToolDescriptor {
        studio: "anim2d",
        command_id: "anim2d.newProject",
        mcp_dispatch: "mods_sidecar:anim2d",
        name: "New 2D Cel & Rig Project",
        category: "Animate 2D / Project",
        summary: "Creates a 2D cel animation and skeletal character rig project.",
    },
    ProToolDescriptor {
        studio: "anim2d",
        command_id: "anim2d.addCelStroke",
        mcp_dispatch: "mods_sidecar:anim2d",
        name: "Draw Cel Pressure Stroke",
        category: "Animate 2D / Cel",
        summary: "Adds Catmull-Rom pressure-interpolated brush strokes onto cel exposure frames (1s/2s/3s holds).",
    },
    ProToolDescriptor {
        studio: "anim2d",
        command_id: "anim2d.setOnionSkin",
        mcp_dispatch: "mods_sidecar:anim2d",
        name: "Configure Onion-Skinning",
        category: "Animate 2D / Cel",
        summary: "Configures previous-red / next-blue onion-skin ghost frame range and opacity.",
    },
    ProToolDescriptor {
        studio: "anim2d",
        command_id: "anim2d.createSkeleton",
        mcp_dispatch: "mods_sidecar:anim2d",
        name: "Create 2D Bone Skeleton",
        category: "Animate 2D / Rigging",
        summary: "Builds hierarchical 2D character skeletons with joint angular limits and spring follow-through bones.",
    },
    ProToolDescriptor {
        studio: "anim2d",
        command_id: "anim2d.solveIk",
        mcp_dispatch: "mods_sidecar:anim2d",
        name: "Solve 2-Bone & Multi-Bone FABRIK IK",
        category: "Animate 2D / Rigging",
        summary: "Real-time analytic 2-bone IK and constrained multi-bone FABRIK inverse kinematics.",
    },
    ProToolDescriptor {
        studio: "anim2d",
        command_id: "anim2d.bindMesh",
        mcp_dispatch: "mods_sidecar:anim2d",
        name: "Bind & Deform Skinned Cutout Mesh",
        category: "Animate 2D / Skinning",
        summary: "Automatic top-4 bone-distance Linear Blend Skinning for rigging PNG cutouts or vector characters.",
    },
    ProToolDescriptor {
        studio: "anim2d",
        command_id: "anim2d.autoLipSync",
        mcp_dispatch: "mods_sidecar:anim2d",
        name: "Automatic Voiceover Lip-Sync",
        category: "Animate 2D / Lip-Sync",
        summary: "FFT formant-ratio phoneme analyzer mapping PCM voiceover to Preston Blair 9-mouth visemes.",
    },
    ProToolDescriptor {
        studio: "anim2d",
        command_id: "anim2d.setStateTrigger",
        mcp_dispatch: "mods_sidecar:anim2d",
        name: "Trigger Animation State Machine",
        category: "Animate 2D / State Machine",
        summary: "Transitions between Idle, Talk, Walk, Wave, and React states with smooth pose cross-fading.",
    },
    ProToolDescriptor {
        studio: "anim2d",
        command_id: "anim2d.renderFrameRgba",
        mcp_dispatch: "mods_sidecar:anim2d",
        name: "Render 2D Animation RGBA Frame",
        category: "Animate 2D / Render",
        summary: "Renders composited cel, onion-skin, skinned character, and mouth visemes to RGBA8 for Edit/Motion.",
    },
    // ---- Layout & Deck Studio (9 commands via `cocut-mod-layout` sidecar IPC) ----
    ProToolDescriptor {
        studio: "layout",
        command_id: "layout.newDocument",
        mcp_dispatch: "mods_sidecar:layout",
        name: "New Print or Pitch Deck Document",
        category: "Layout / Document",
        summary: "Creates multi-page Print (A4/Letter/Magazine/Poster) or 16:9/9:16 Pitch Deck documents.",
    },
    ProToolDescriptor {
        studio: "layout",
        command_id: "layout.applyMaster",
        mcp_dispatch: "mods_sidecar:layout",
        name: "Apply Master Page Template",
        category: "Layout / Masters",
        summary: "Applies inherited Master Pages with persistent headers, footers, guides, and dynamic {page}/{total} tokens.",
    },
    ProToolDescriptor {
        studio: "layout",
        command_id: "layout.flowTextStory",
        mcp_dispatch: "mods_sidecar:layout",
        name: "Flow Linked Multi-Column Text Story",
        category: "Layout / Typography",
        summary: "Flows long articles across linked columns and pages with exact overflow tracking.",
    },
    ProToolDescriptor {
        studio: "layout",
        command_id: "layout.addSlide",
        mcp_dispatch: "mods_sidecar:layout",
        name: "Add Presentation Slide",
        category: "Layout / Deck",
        summary: "Adds a new slide with semantic tags for automatic Magic Move transitions.",
    },
    ProToolDescriptor {
        studio: "layout",
        command_id: "layout.renderMagicMove",
        mcp_dispatch: "mods_sidecar:layout",
        name: "Render Magic Move Slide Transition",
        category: "Layout / Presentation",
        summary: "Matches objects across slides and renders cubic-eased Magic Move morph frames to RGBA.",
    },
    ProToolDescriptor {
        studio: "layout",
        command_id: "layout.runPreflight",
        mcp_dispatch: "mods_sidecar:layout",
        name: "Run Print Preflight Audit",
        category: "Layout / Preflight",
        summary: "Checks missing fonts, text overflow, image DPI < 300, bleed/trim safety, and CMYK ink coverage.",
    },
    ProToolDescriptor {
        studio: "layout",
        command_id: "layout.exportPdf",
        mcp_dispatch: "mods_sidecar:layout",
        name: "Export Vector PDF 1.4",
        category: "Layout / Export",
        summary: "Pure-Rust multi-page vector PDF 1.4 writer with optional bleed box and crop marks.",
    },
    ProToolDescriptor {
        studio: "layout",
        command_id: "layout.exportVideoTimelinePlan",
        mcp_dispatch: "mods_sidecar:layout",
        name: "Turn Deck into Narrated Video Plan",
        category: "Layout / Cross-Studio",
        summary: "Compiles slides, Magic Move segments, and speaker notes into an Edit studio timeline blueprint.",
    },
    ProToolDescriptor {
        studio: "layout",
        command_id: "layout.exportSvg",
        mcp_dispatch: "mods_sidecar:layout",
        name: "Export Page as SVG",
        category: "Layout / Export",
        summary: "Exports any layout page or deck slide as clean vector SVG.",
    },
    // ---- NodeLab Studio (12 commands via `cocut-mod-nodelab` sidecar IPC) ----
    ProToolDescriptor {
        studio: "nodelab",
        command_id: "nodelab.newGraph",
        mcp_dispatch: "mods_sidecar:nodelab",
        name: "New Procedural Node Graph",
        category: "NodeLab / Graph",
        summary: "Creates an empty typed-socket DAG with dirty-node caching and adaptive preview resolution.",
    },
    ProToolDescriptor {
        studio: "nodelab",
        command_id: "nodelab.loadPreset",
        mcp_dispatch: "mods_sidecar:nodelab",
        name: "Load Pro Procedural Graph Preset",
        category: "NodeLab / Presets",
        summary: "Loads 1 of 10 handcrafted presets (Liquid Chrome, Cyber Hologram, Stone PBR, Audio Plasma, Voronoi Caustics, etc.).",
    },
    ProToolDescriptor {
        studio: "nodelab",
        command_id: "nodelab.addNode",
        mcp_dispatch: "mods_sidecar:nodelab",
        name: "Add Procedural Node (39 Types)",
        category: "NodeLab / Graph",
        summary: "Adds Noise, Voronoi, SDF, Reaction-Diffusion, Curl Fluid, ColorRamp, Normal/AO, Blur, Warp, or Output nodes.",
    },
    ProToolDescriptor {
        studio: "nodelab",
        command_id: "nodelab.connect",
        mcp_dispatch: "mods_sidecar:nodelab",
        name: "Connect Typed Node Sockets",
        category: "NodeLab / Graph",
        summary: "Connects output to input sockets with safe type coercion and automatic cycle rejection.",
    },
    ProToolDescriptor {
        studio: "nodelab",
        command_id: "nodelab.disconnect",
        mcp_dispatch: "mods_sidecar:nodelab",
        name: "Disconnect Node Wire",
        category: "NodeLab / Graph",
        summary: "Removes a wire and invalidates downstream dirty caches.",
    },
    ProToolDescriptor {
        studio: "nodelab",
        command_id: "nodelab.setParam",
        mcp_dispatch: "mods_sidecar:nodelab",
        name: "Set Node Parameter",
        category: "NodeLab / Graph",
        summary: "Updates a node slider/color/enum and incrementally invalidates only downstream nodes.",
    },
    ProToolDescriptor {
        studio: "nodelab",
        command_id: "nodelab.evaluateRgba",
        mcp_dispatch: "mods_sidecar:nodelab",
        name: "Evaluate Node Graph to RGBA",
        category: "NodeLab / Render",
        summary: "Evaluates the DAG with dirty-cache reuse at adaptive preview or full resolution.",
    },
    ProToolDescriptor {
        studio: "nodelab",
        command_id: "nodelab.evaluatePbrMaps",
        mcp_dispatch: "mods_sidecar:nodelab",
        name: "Evaluate 4-Map PBR Material",
        category: "NodeLab / PBR",
        summary: "Outputs Albedo, Normal, Roughness, and Height texture maps for Studio 3D and Motion.",
    },
    ProToolDescriptor {
        studio: "nodelab",
        command_id: "nodelab.publishAsCustomFxMod",
        mcp_dispatch: "mods_sidecar:nodelab",
        name: "Publish Graph as Live CoCut Mod",
        category: "NodeLab / Mods",
        summary: "Transpiles the graph to self-contained WGSL + JSON recipe in mods/custom-fx/ for 0-second hot-reload across all studios.",
    },
    ProToolDescriptor {
        studio: "nodelab",
        command_id: "nodelab.exportWgsl",
        mcp_dispatch: "mods_sidecar:nodelab",
        name: "Transpile Node Graph to WGSL",
        category: "NodeLab / Shaders",
        summary: "Generates clean WGSL fragment shader source and uniform parameter struct.",
    },
    ProToolDescriptor {
        studio: "nodelab",
        command_id: "nodelab.listPresets",
        mcp_dispatch: "mods_sidecar:nodelab",
        name: "List NodeLab Presets",
        category: "NodeLab / Presets",
        summary: "Lists all 10 built-in procedural graph presets.",
    },
    ProToolDescriptor {
        studio: "nodelab",
        command_id: "nodelab.listNodeTypes",
        mcp_dispatch: "mods_sidecar:nodelab",
        name: "List All 39 Node Types",
        category: "NodeLab / Discovery",
        summary: "Lists all 39 procedural node descriptors, sockets, and parameter defaults.",
    },
    // ---- Storyboard Studio (15 commands via `cocut-mod-board` sidecar IPC) ----
    ProToolDescriptor {
        studio: "board",
        command_id: "board.newBoard",
        mcp_dispatch: "mods_sidecar:board",
        name: "New Infinite Storyboard",
        category: "Storyboard / Project",
        summary: "Creates a quadtree-indexed infinite pre-production canvas supporting 10,000+ items.",
    },
    ProToolDescriptor {
        studio: "board",
        command_id: "board.addShotCard",
        mcp_dispatch: "mods_sidecar:board",
        name: "Add Shot Card",
        category: "Storyboard / Shots",
        summary: "Adds a shot card with duration, lens, camera move, dialogue/VO, VFX/SFX tags, and status color.",
    },
    ProToolDescriptor {
        studio: "board",
        command_id: "board.addNote",
        mcp_dispatch: "mods_sidecar:board",
        name: "Add Sticky Note",
        category: "Storyboard / Notes",
        summary: "Places a colored sticky note anywhere on the infinite board.",
    },
    ProToolDescriptor {
        studio: "board",
        command_id: "board.connect",
        mcp_dispatch: "mods_sidecar:board",
        name: "Connect Board Items",
        category: "Storyboard / Flow",
        summary: "Creates a directional connector arrow between shots, notes, or beat columns.",
    },
    ProToolDescriptor {
        studio: "board",
        command_id: "board.importFountainScript",
        mcp_dispatch: "mods_sidecar:board",
        name: "Import Fountain Screenplay -> Shot Strip",
        category: "Storyboard / Script",
        summary: "Parses Fountain 1.1 screenplays with WPM runtime estimation and auto-generates visual shot cards.",
    },
    ProToolDescriptor {
        studio: "board",
        command_id: "board.queryViewport",
        mcp_dispatch: "mods_sidecar:board",
        name: "Quadtree Viewport Query",
        category: "Storyboard / Spatial",
        summary: "O(log N) flat-arena quadtree frustum culling returning only visible items in a viewport rect.",
    },
    ProToolDescriptor {
        studio: "board",
        command_id: "board.buildEditTimelinePlan",
        mcp_dispatch: "mods_sidecar:board",
        name: "Build CoCut Edit Timeline Blueprint",
        category: "Storyboard / Cross-Studio",
        summary: "Compiles ordered shots, VO timing, VFX tags, and SoundForge SFX cues into a 254016000000-tick Edit timeline plan.",
    },
    ProToolDescriptor {
        studio: "board",
        command_id: "board.exportShotListMarkdown",
        mcp_dispatch: "mods_sidecar:board",
        name: "Export Shot List Markdown",
        category: "Storyboard / Export",
        summary: "Exports a clean production shot list table in Markdown.",
    },
    ProToolDescriptor {
        studio: "board",
        command_id: "board.addColumn",
        mcp_dispatch: "mods_sidecar:board",
        name: "Add Beat-Sheet Column",
        category: "Storyboard / Structure",
        summary: "Adds an Act / Hook / Climax / Outro section column to organize shots.",
    },
    ProToolDescriptor {
        studio: "board",
        command_id: "board.addReferenceImage",
        mcp_dispatch: "mods_sidecar:board",
        name: "Pin Reference Image",
        category: "Storyboard / Moodboard",
        summary: "Pins a visual reference card onto the board.",
    },
    ProToolDescriptor {
        studio: "board",
        command_id: "board.addPaletteChip",
        mcp_dispatch: "mods_sidecar:board",
        name: "Add Color Palette Chip",
        category: "Storyboard / Color",
        summary: "Places a labeled color chip for look-dev reference.",
    },
    ProToolDescriptor {
        studio: "board",
        command_id: "board.moveItem",
        mcp_dispatch: "mods_sidecar:board",
        name: "Move Board Item",
        category: "Storyboard / Layout",
        summary: "Repositions a board item with undoable delta history.",
    },
    ProToolDescriptor {
        studio: "board",
        command_id: "board.deleteItem",
        mcp_dispatch: "mods_sidecar:board",
        name: "Delete Board Item",
        category: "Storyboard / Edit",
        summary: "Deletes a board item and connected arrows with full undo support.",
    },
    ProToolDescriptor {
        studio: "board",
        command_id: "board.undo",
        mcp_dispatch: "mods_sidecar:board",
        name: "Undo Board Action",
        category: "Storyboard / History",
        summary: "Reverts the last delta operation on the storyboard.",
    },
    ProToolDescriptor {
        studio: "board",
        command_id: "board.redo",
        mcp_dispatch: "mods_sidecar:board",
        name: "Redo Board Action",
        category: "Storyboard / History",
        summary: "Re-applies the last undone operation on the storyboard.",
    },
    // ---- Modular `mods/` & `mods/custom-fx/` Workshop (3 tools) ----
    ProToolDescriptor {
        studio: "mods",
        command_id: "mods.list",
        mcp_dispatch: "mods_list",
        name: "List Studio Mods & Custom FX",
        category: "Workshop / Mods",
        summary: "Lists installed sidecar studio mods, bundled fallbacks, search roots, diagnostics, and active mods/custom-fx/ shaders & recipes.",
    },
    ProToolDescriptor {
        studio: "mods",
        command_id: "mods.reloadCustomFx",
        mcp_dispatch: "mods_reload_custom_fx",
        name: "Hot-Reload mods/custom-fx/",
        category: "Workshop / Mods",
        summary: "0-second mtime+size hot-reload of .wgsl shaders and .json recipes inside mods/custom-fx/ (optionally writing starter examples).",
    },
    ProToolDescriptor {
        studio: "mods",
        command_id: "mods.writeCustomFx",
        mcp_dispatch: "mods_write_custom_fx",
        name: "Write Custom WGSL Shader or JSON Recipe",
        category: "Workshop / Mods",
        summary: "Safely writes a validated .wgsl shader or .json effect/preset recipe into mods/custom-fx/ and hot-reloads it immediately.",
    },
    // ---- Whiteboard Explainer Studio (7 commands via `whiteboard_run`) ----
    ProToolDescriptor {
        studio: "whiteboard",
        command_id: "whiteboard.newBoard",
        mcp_dispatch: "whiteboard_run",
        name: "Create New Whiteboard Explainer",
        category: "Whiteboard / Project",
        summary: "Creates a kinematic hand-drawn whiteboard explainer with optional sample storytelling board.",
    },
    ProToolDescriptor {
        studio: "whiteboard",
        command_id: "whiteboard.addStroke",
        mcp_dispatch: "whiteboard_run",
        name: "Add Kinematic Hand-Drawn Stroke",
        category: "Whiteboard / Drawing",
        summary: "Adds minimum-jerk two-thirds-power-law hand-drawn strokes with 5 physical nibs.",
    },
    ProToolDescriptor {
        studio: "whiteboard",
        command_id: "whiteboard.addDiagramNode",
        mcp_dispatch: "whiteboard_run",
        name: "Add Hand-Drawn Diagram Node",
        category: "Whiteboard / Diagrams",
        summary: "Places labeled sketch boxes, diamonds, circles, or callout nodes drawn live by the nib.",
    },
    ProToolDescriptor {
        studio: "whiteboard",
        command_id: "whiteboard.syncToVoiceover",
        mcp_dispatch: "whiteboard_run",
        name: "Sync Strokes to Voiceover Markers",
        category: "Whiteboard / Timing",
        summary: "Aligns stroke reveal choreography and natural pen-lift pauses to voiceover timestamps.",
    },
    ProToolDescriptor {
        studio: "whiteboard",
        command_id: "whiteboard.setSurface",
        mcp_dispatch: "whiteboard_run",
        name: "Switch Whiteboard Surface",
        category: "Whiteboard / Surfaces",
        summary: "Switches between Warm Cotton Paper, Obsidian Slate Chalkboard, Frosted Lightboard Glass, and Architect Blueprint.",
    },
    ProToolDescriptor {
        studio: "whiteboard",
        command_id: "whiteboard.renderFrame",
        mcp_dispatch: "whiteboard_run",
        name: "Render Whiteboard RGBA Frame",
        category: "Whiteboard / Render",
        summary: "Renders an anti-aliased reveal frame with critically-damped camera and minimalist stylus reticle.",
    },
    ProToolDescriptor {
        studio: "whiteboard",
        command_id: "whiteboard.listSurfaces",
        mcp_dispatch: "whiteboard_run",
        name: "List Whiteboard Surfaces",
        category: "Whiteboard / Discovery",
        summary: "Lists all 4 procedural drawing surfaces and hex palettes.",
    },
    // ---- TypeForge Foundry Studio (8 commands via `typeforge_run`) ----
    ProToolDescriptor {
        studio: "typeforge",
        command_id: "typeforge.newFont",
        mcp_dispatch: "typeforge_run",
        name: "New Geometric Font Project",
        category: "TypeForge / Project",
        summary: "Creates a variable geometric typeface with Light and Bold masters for printable ASCII.",
    },
    ProToolDescriptor {
        studio: "typeforge",
        command_id: "typeforge.setVariableAxis",
        mcp_dispatch: "typeforge_run",
        name: "Set Variable Weight / Slant / Tracking",
        category: "TypeForge / Axes",
        summary: "Interpolates variable Weight, Slant, and Tracking axes continuously across glyph masters.",
    },
    ProToolDescriptor {
        studio: "typeforge",
        command_id: "typeforge.setGlyphContour",
        mcp_dispatch: "typeforge_run",
        name: "Replace Glyph Contours",
        category: "TypeForge / Glyphs",
        summary: "Edits vector Bezier contours, advance width, and left side bearing for any Unicode codepoint.",
    },
    ProToolDescriptor {
        studio: "typeforge",
        command_id: "typeforge.computeOpticalKerning",
        mcp_dispatch: "typeforge_run",
        name: "Compute Optical Kerning Pairs",
        category: "TypeForge / Kerning",
        summary: "Runs horizontal band-based optical spacing analysis to generate balanced kerning pairs.",
    },
    ProToolDescriptor {
        studio: "typeforge",
        command_id: "typeforge.exportTtf",
        mcp_dispatch: "typeforge_run",
        name: "Export Binary TrueType (.ttf)",
        category: "TypeForge / Export",
        summary: "Writes spec-compliant big-endian SFNT .ttf with sorted checksummed OpenType tables.",
    },
    ProToolDescriptor {
        studio: "typeforge",
        command_id: "typeforge.verifyTtf",
        mcp_dispatch: "typeforge_run",
        name: "Verify TrueType Binary Checksums",
        category: "TypeForge / QA",
        summary: "Audits SFNT magic, ASCII table order, per-table checksums, and head checkSumAdjustment.",
    },
    ProToolDescriptor {
        studio: "typeforge",
        command_id: "typeforge.listGlyphs",
        mcp_dispatch: "typeforge_run",
        name: "List Glyph Inventory & Metrics",
        category: "TypeForge / Discovery",
        summary: "Lists font glyphs, Unicode codepoints, and advance metrics.",
    },
    ProToolDescriptor {
        studio: "typeforge",
        command_id: "typeforge.renderSpecimen",
        mcp_dispatch: "typeforge_run",
        name: "Render Anti-Aliased Specimen RGBA",
        category: "TypeForge / Preview",
        summary: "Renders a 4x supersampled anti-aliased RGBA specimen banner.",
    },
    // ---- Cartography Map Studio (10 commands via `cartography_run`) ----
    ProToolDescriptor {
        studio: "cartography",
        command_id: "cartography.newMap",
        mcp_dispatch: "cartography_run",
        name: "New Documentary Map",
        category: "Cartography / Project",
        summary: "Creates a documentary map project with built-in simplified world coastlines.",
    },
    ProToolDescriptor {
        studio: "cartography",
        command_id: "cartography.setProjection",
        mcp_dispatch: "cartography_run",
        name: "Switch Map Projection",
        category: "Cartography / Projections",
        summary: "Switches between OrthographicGlobe3D, MercatorEditorial, and IsometricRelief projections.",
    },
    ProToolDescriptor {
        studio: "cartography",
        command_id: "cartography.setTheme",
        mcp_dispatch: "cartography_run",
        name: "Switch Map Luxury Theme",
        category: "Cartography / Themes",
        summary: "Switches between ObsidianNoir, EditorialWarmPaper, and StudioRelief map themes.",
    },
    ProToolDescriptor {
        studio: "cartography",
        command_id: "cartography.importGeoJson",
        mcp_dispatch: "cartography_run",
        name: "Import GeoJSON Polygons & Lines",
        category: "Cartography / Data",
        summary: "Imports FeatureCollection, Feature, Polygon, MultiPolygon, LineString, and MultiLineString GeoJSON.",
    },
    ProToolDescriptor {
        studio: "cartography",
        command_id: "cartography.addRoute",
        mcp_dispatch: "cartography_run",
        name: "Add Animated Great-Circle Route",
        category: "Cartography / Routes",
        summary: "Adds spherical slerp great-circle or spline trim-path routes with glowing lead beacons.",
    },
    ProToolDescriptor {
        studio: "cartography",
        command_id: "cartography.addPin",
        mcp_dispatch: "cartography_run",
        name: "Add Callout Pin Marker",
        category: "Cartography / Markers",
        summary: "Places labeled latitude/longitude callout pins on the map.",
    },
    ProToolDescriptor {
        studio: "cartography",
        command_id: "cartography.addRegionHighlight",
        mcp_dispatch: "cartography_run",
        name: "Add Elevated Region Highlight",
        category: "Cartography / Regions",
        summary: "Adds highlighted extruded geographic regions.",
    },
    ProToolDescriptor {
        studio: "cartography",
        command_id: "cartography.addCameraKeyframe",
        mcp_dispatch: "cartography_run",
        name: "Add Camera Fly-To Keyframe",
        category: "Cartography / Camera",
        summary: "Adds shortest-arc antimeridian-wrapping fly-to camera keyframes.",
    },
    ProToolDescriptor {
        studio: "cartography",
        command_id: "cartography.listThemes",
        mcp_dispatch: "cartography_run",
        name: "List Map Themes & Projections",
        category: "Cartography / Discovery",
        summary: "Lists supported map projections and luxury color themes.",
    },
    ProToolDescriptor {
        studio: "cartography",
        command_id: "cartography.renderFrame",
        mcp_dispatch: "cartography_run",
        name: "Render Map RGBA Frame",
        category: "Cartography / Render",
        summary: "Renders an anti-aliased map frame at a specified animation timestamp.",
    },
    // ---- AssetVault Procedural Library (6 commands via `assetvault_run`) ----
    ProToolDescriptor {
        studio: "assetvault",
        command_id: "assetvault.search",
        mcp_dispatch: "assetvault_run",
        name: "Search Built-In Creative Assets",
        category: "AssetVault / Discovery",
        summary: "Searches the zero-network 23-item tagged procedural, vector, and Foley library.",
    },
    ProToolDescriptor {
        studio: "assetvault",
        command_id: "assetvault.listCategories",
        mcp_dispatch: "assetvault_run",
        name: "List AssetVault Categories",
        category: "AssetVault / Discovery",
        summary: "Lists all 7 categories (FilmBurn, HalationGrain, ArchivalPaper, MotionArrow, LowerThird, Primitive3D, FoleyStem).",
    },
    ProToolDescriptor {
        studio: "assetvault",
        command_id: "assetvault.describeAsset",
        mcp_dispatch: "assetvault_run",
        name: "Inspect Asset Entry Metadata",
        category: "AssetVault / Discovery",
        summary: "Returns metadata, tags, and output kind for an AssetVault item.",
    },
    ProToolDescriptor {
        studio: "assetvault",
        command_id: "assetvault.generateRgba",
        mcp_dispatch: "assetvault_run",
        name: "Generate Procedural RGBA Overlay / 3D Primitive",
        category: "AssetVault / Generate",
        summary: "Generates deterministic RGBA film burns, halation plates, torn paper, lower-thirds, or ray-marched 3D primitives.",
    },
    ProToolDescriptor {
        studio: "assetvault",
        command_id: "assetvault.generateSvg",
        mcp_dispatch: "assetvault_run",
        name: "Generate Vector SVG Path Asset",
        category: "AssetVault / Generate",
        summary: "Generates crisp scalable SVG paths for motion arrows and editorial overlays.",
    },
    ProToolDescriptor {
        studio: "assetvault",
        command_id: "assetvault.generateFoleyWav",
        mcp_dispatch: "assetvault_run",
        name: "Generate 48 kHz Procedural Foley WAV",
        category: "AssetVault / Audio",
        summary: "Synthesizes 48 kHz 16-bit RIFF WAV stems (WhooshCrisp, RiserTension, SubDrop, ShutterTick).",
    },
    // ---- CreatorPack 8-in-1 Side-Studios (18 commands via `creatorpack_run`) ----
    ProToolDescriptor {
        studio: "creatorpack",
        command_id: "creator.listStudios",
        mcp_dispatch: "creatorpack_run",
        name: "List 8 CreatorPack Sub-Studios",
        category: "CreatorPack / Discovery",
        summary: "Lists Smart Clip Finder, Screen Mockup, Product Stage, Voice Narrator, Motion Comic, Music Viz, Script Rough-Cut, and Interactive Scene.",
    },
    ProToolDescriptor {
        studio: "creatorpack",
        command_id: "creator.clips.find",
        mcp_dispatch: "creatorpack_run",
        name: "Smart Clip Finder (9:16 Hooks)",
        category: "CreatorPack / Clips",
        summary: "Ranks non-overlapping 9:16 short windows with auto-reframe crop keyframes and captions.",
    },
    ProToolDescriptor {
        studio: "creatorpack",
        command_id: "creator.mockup.renderChat",
        mcp_dispatch: "creatorpack_run",
        name: "Render Chat Thread Mockup",
        category: "CreatorPack / Mockup",
        summary: "Renders dark/light chat bubbles with optional typing indicators.",
    },
    ProToolDescriptor {
        studio: "creatorpack",
        command_id: "creator.mockup.renderChyron",
        mcp_dispatch: "creatorpack_run",
        name: "Render Broadcast Chyron",
        category: "CreatorPack / Mockup",
        summary: "Renders slide-in broadcast lower-third chyron with LIVE badge.",
    },
    ProToolDescriptor {
        studio: "creatorpack",
        command_id: "creator.mockup.renderQuote",
        mcp_dispatch: "creatorpack_run",
        name: "Render Editorial Quote Card",
        category: "CreatorPack / Mockup",
        summary: "Renders typography-first quote card graphic.",
    },
    ProToolDescriptor {
        studio: "creatorpack",
        command_id: "creator.mockup.renderPhone",
        mcp_dispatch: "creatorpack_run",
        name: "Render Phone Device Mockup",
        category: "CreatorPack / Mockup",
        summary: "Renders clean bezel phone mockup frame.",
    },
    ProToolDescriptor {
        studio: "creatorpack",
        command_id: "creator.stage3d.render",
        mcp_dispatch: "creatorpack_run",
        name: "3D Product Commercial Stage",
        category: "CreatorPack / Product 3D",
        summary: "Ray-marches Bottle, SmartphoneSlab, PackagingBox, or Pedestal with dual rim lights and glossy reflection.",
    },
    ProToolDescriptor {
        studio: "creatorpack",
        command_id: "creator.voice.processChain",
        mcp_dispatch: "creatorpack_run",
        name: "Broadcast Voice DSP Chain",
        category: "CreatorPack / Voice",
        summary: "Applies CinemaTrailer, IntimatePodcast, VintageRadio, DocumentaryNarrator, or CrispExplainer chains.",
    },
    ProToolDescriptor {
        studio: "creatorpack",
        command_id: "creator.voice.calcTiming",
        mcp_dispatch: "creatorpack_run",
        name: "Script Timing & Breath Planner",
        category: "CreatorPack / Voice",
        summary: "Calculates line timings, breath pauses, and room-tone spans.",
    },
    ProToolDescriptor {
        studio: "creatorpack",
        command_id: "creator.comic.solveLayout",
        mcp_dispatch: "creatorpack_run",
        name: "Solve Motion-Comic Panel Layout",
        category: "CreatorPack / Comic",
        summary: "Solves ClassicGrid, DiagonalAction, MangaCascade, or HeroSplash layouts.",
    },
    ProToolDescriptor {
        studio: "creatorpack",
        command_id: "creator.comic.renderPage",
        mcp_dispatch: "creatorpack_run",
        name: "Render Motion-Comic Page",
        category: "CreatorPack / Comic",
        summary: "Renders Ben-Day halftones, speed-lines, ink borders, and speech/thought/shout balloons.",
    },
    ProToolDescriptor {
        studio: "creatorpack",
        command_id: "creator.music.analyze",
        mcp_dispatch: "creatorpack_run",
        name: "Analyze Audio 16-Band Spectrum",
        category: "CreatorPack / Music Viz",
        summary: "Runs 16-band Goertzel DFT spectrum and bass beat detection.",
    },
    ProToolDescriptor {
        studio: "creatorpack",
        command_id: "creator.music.renderViz",
        mcp_dispatch: "creatorpack_run",
        name: "Render Music & Lyric Visualizer",
        category: "CreatorPack / Music Viz",
        summary: "Renders RadialRing, SpectrumBars, MirroredWaveform, or DualPulse visuals.",
    },
    ProToolDescriptor {
        studio: "creatorpack",
        command_id: "creator.roughcut.build",
        mcp_dispatch: "creatorpack_run",
        name: "Build Script-to-Rough-Cut EDL",
        category: "CreatorPack / Rough Cut",
        summary: "Aligns takes with Jaccard/bigram matching, strips retakes/fillers, extracts B-ROLL markers, and emits CMX-3600 EDL.",
    },
    ProToolDescriptor {
        studio: "creatorpack",
        command_id: "creator.interactive.step",
        mcp_dispatch: "creatorpack_run",
        name: "Step Interactive Scene Hotspot FSM",
        category: "CreatorPack / Interactive",
        summary: "Triggers hotspots, advances scene runtime state, or navigates back.",
    },
    ProToolDescriptor {
        studio: "creatorpack",
        command_id: "creator.interactive.validate",
        mcp_dispatch: "creatorpack_run",
        name: "Validate Interactive Scene Graph",
        category: "CreatorPack / Interactive",
        summary: "Validates node links, reachability, and hotspot transition integrity.",
    },
    ProToolDescriptor {
        studio: "creatorpack",
        command_id: "creator.interactive.exportJson",
        mcp_dispatch: "creatorpack_run",
        name: "Export Interactive Scene JSON",
        category: "CreatorPack / Interactive",
        summary: "Serializes the scene graph as portable JSON.",
    },
    ProToolDescriptor {
        studio: "creatorpack",
        command_id: "creator.interactive.exportHtml",
        mcp_dispatch: "creatorpack_run",
        name: "Export Self-Contained HTML5 Scene",
        category: "CreatorPack / Interactive",
        summary: "Exports a playable interactive HTML5 document.",
    },
    // ---- CoCut v1.0 Craft Superpowers & Platform Engine (14 via `craft_superpower_run`) ----
    ProToolDescriptor {
        studio: "craft",
        command_id: "craft.cinemaCamera",
        mcp_dispatch: "craft_superpower_run",
        name: "Cinema Camera Director",
        category: "Craft / Camera",
        summary: "Evaluates 7 cinema camera move presets, 4 lens profiles (including Anamorphic 40mm 2x), and oval bokeh.",
    },
    ProToolDescriptor {
        studio: "craft",
        command_id: "craft.lightingDesk",
        mcp_dispatch: "craft_superpower_run",
        name: "Studio Lighting Desk",
        category: "Craft / Lighting",
        summary: "Manages 3-point softbox/rim/practical/bounce lights, Kelvin-to-linear RGB conversion, and frame relighting.",
    },
    ProToolDescriptor {
        studio: "craft",
        command_id: "craft.tactileSfx",
        mcp_dispatch: "craft_superpower_run",
        name: "Tactile UI Sound Design",
        category: "Craft / Audio",
        summary: "Synthesizes QuietLuxury / PrecisionCamera / Silent tactile clicks, dial detents, snaps, and chimes.",
    },
    ProToolDescriptor {
        studio: "craft",
        command_id: "craft.timelapse",
        mcp_dispatch: "craft_superpower_run",
        name: "Creation Timelapse Recorder",
        category: "Craft / Replay",
        summary: "Monitors bounded odd-interior decimated session timelapse snapshots (15s / 30s / 60s).",
    },
    ProToolDescriptor {
        studio: "craft",
        command_id: "craft.beforeAfterWipe",
        mcp_dispatch: "craft_superpower_run",
        name: "Before / After Wipe Comparison",
        category: "Craft / Compare",
        summary: "Generates eased split-curtain before/after comparison wipes with obsidian/cobalt divider.",
    },
    ProToolDescriptor {
        studio: "craft",
        command_id: "craft.visualDnaCloner",
        mcp_dispatch: "craft_superpower_run",
        name: "Visual DNA Cloner",
        category: "Craft / Style",
        summary: "Extracts luma curve, 5-swatch palette, grain variance, halation, and cut cadence from reference frames.",
    },
    ProToolDescriptor {
        studio: "craft",
        command_id: "craft.multiverseBranching",
        mcp_dispatch: "craft_superpower_run",
        name: "Multiverse Branching Tree",
        category: "Craft / Versions",
        summary: "Forks, switches, A/B compares, and merges creative branches inside a single project.",
    },
    ProToolDescriptor {
        studio: "craft",
        command_id: "craft.macroAutomator",
        mcp_dispatch: "craft_superpower_run",
        name: "Cross-Studio Macro Automator",
        category: "Craft / Automation",
        summary: "Records, validates, and dry-runs repeatable parameterized multi-studio macro pipelines.",
    },
    ProToolDescriptor {
        studio: "craft",
        command_id: "craft.colabGpuBurst",
        mcp_dispatch: "craft_superpower_run",
        name: "Colab GPU Burst Bridge",
        category: "Craft / Cloud GPU",
        summary: "Builds L4/A100 GPU burst payloads (denoise, optical flow, upscale, relight, stems) with local fallback.",
    },
    ProToolDescriptor {
        studio: "craft",
        command_id: "craft.projectHealthCheck",
        mcp_dispatch: "craft_superpower_run",
        name: "Project Health Check & Auto-Fix",
        category: "Craft / QA",
        summary: "Scans media links, true peak dBFS, low-DPI upscaling, and 9:16 caption safe areas with Fix All.",
    },
    ProToolDescriptor {
        studio: "craft",
        command_id: "craft.modStore",
        mcp_dispatch: "craft_superpower_run",
        name: "Mod Store, Delta Updates & File Assoc",
        category: "Platform / Store",
        summary: "Lists 15 studio mods + 2 FX packs, installs/enables/disables/uninstalls, computes 64 KiB SHA-256 delta patches, and generates .cocut file-assoc scripts.",
    },
    ProToolDescriptor {
        studio: "craft",
        command_id: "craft.crashShieldSnapshots",
        mcp_dispatch: "craft_superpower_run",
        name: "Crash Shield Time-Machine Snapshots",
        category: "Platform / Recovery",
        summary: "Creates, lists, diffs, rolls back, and deletes CRC32-verified milestone project snapshots.",
    },
    ProToolDescriptor {
        studio: "craft",
        command_id: "craft.hwAccel",
        mcp_dispatch: "craft_superpower_run",
        name: "Hardware Encode Probe & Multi-Deliverable Plan",
        category: "Platform / Export",
        summary: "Safely probes NVENC/QSV/AMF/VideoToolbox/VA-API/SIMD fallback and builds Creator Pack export plans.",
    },
    ProToolDescriptor {
        studio: "craft",
        command_id: "craft.perfEngine",
        mcp_dispatch: "craft_superpower_run",
        name: "Weak-Laptop Tile Engine & Idle Governor",
        category: "Platform / Performance",
        summary: "Reports <300 MB tile budget, 64x64 dirty tile size, 60fps deadline, and idle studio unload signals.",
    },
];

/// Return filtered JSON catalog of all 5-studio pro tools + `mods/` workshop + Brand Kit / Command Palette metadata.
pub fn studio_pro_tools_json(studio_filter: Option<&str>, query: Option<&str>) -> Value {
    let studio_lc = studio_filter.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty() && s != "all");
    let query_lc = query.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty());

    let tools: Vec<Value> = PRO_STUDIO_TOOLS
        .iter()
        .filter(|t| {
            let studio_ok = studio_lc.as_ref().is_none_or(|s| t.studio == s.as_str());
            let query_ok = query_lc.as_ref().is_none_or(|q| {
                t.command_id.to_ascii_lowercase().contains(q)
                    || t.name.to_ascii_lowercase().contains(q)
                    || t.category.to_ascii_lowercase().contains(q)
                    || t.summary.to_ascii_lowercase().contains(q)
                    || t.studio.contains(q)
            });
            studio_ok && query_ok
        })
        .map(|t| {
            json!({
                "studio": t.studio,
                "command": t.command_id,
                "mcpTool": t.mcp_dispatch,
                "name": t.name,
                "category": t.category,
                "summary": t.summary,
            })
        })
        .collect();

    json!({
        "totalCatalogTools": PRO_STUDIO_TOOLS.len(),
        "matched": tools.len(),
        "countsByStudio": {
            "edit": PRO_STUDIO_TOOLS.iter().filter(|t| t.studio == "edit").count(),
            "motion": PRO_STUDIO_TOOLS.iter().filter(|t| t.studio == "motion").count(),
            "photo": PRO_STUDIO_TOOLS.iter().filter(|t| t.studio == "photo").count(),
            "vector": PRO_STUDIO_TOOLS.iter().filter(|t| t.studio == "vector").count(),
            "develop": PRO_STUDIO_TOOLS.iter().filter(|t| t.studio == "develop").count(),
            "sound": PRO_STUDIO_TOOLS.iter().filter(|t| t.studio == "sound").count(),
            "3d": PRO_STUDIO_TOOLS.iter().filter(|t| t.studio == "3d").count(),
            "anim2d": PRO_STUDIO_TOOLS.iter().filter(|t| t.studio == "anim2d").count(),
            "layout": PRO_STUDIO_TOOLS.iter().filter(|t| t.studio == "layout").count(),
            "nodelab": PRO_STUDIO_TOOLS.iter().filter(|t| t.studio == "nodelab").count(),
            "board": PRO_STUDIO_TOOLS.iter().filter(|t| t.studio == "board").count(),
            "whiteboard": PRO_STUDIO_TOOLS.iter().filter(|t| t.studio == "whiteboard").count(),
            "typeforge": PRO_STUDIO_TOOLS.iter().filter(|t| t.studio == "typeforge").count(),
            "cartography": PRO_STUDIO_TOOLS.iter().filter(|t| t.studio == "cartography").count(),
            "assetvault": PRO_STUDIO_TOOLS.iter().filter(|t| t.studio == "assetvault").count(),
            "creatorpack": PRO_STUDIO_TOOLS.iter().filter(|t| t.studio == "creatorpack").count(),
            "docuforge": 34usize,
            "stagemap": 13usize,
            "craft": PRO_STUDIO_TOOLS.iter().filter(|t| t.studio == "craft").count(),
            "mods": PRO_STUDIO_TOOLS.iter().filter(|t| t.studio == "mods").count(),
        },
        "commandPalette": {
            "shortcut": "Ctrl+K",
            "macShortcut": "Cmd+K",
            "studios": [
                "edit", "motion", "photo", "vector", "develop", "sound", "3d", "anim2d",
                "layout", "nodelab", "board", "whiteboard", "typeforge", "cartography",
                "assetvault", "creatorpack", "docuforge", "stagemap"
            ],
            "features": [
                "fuzzy-search", "studio-badges", "brand-kit", "asset-shelf", "moodboard",
                "custom-fx", "mod-store", "craft-superpowers", "crash-shield", "colab-gpu-burst"
            ],
        },
        "brandKit": {
            "mcpTool": "brand_kit_inspect",
            "projectField": "brandKit",
            "includes": ["swatches", "fonts", "asset_shelf", "moodboard", "proxy_cache"],
        },
        "tools": tools,
    })
}

/// Snapshot `ModRegistry` as structured JSON for `mods_list` / `mods.list`.
pub fn mods_list_json(reg: &ModRegistry, kind_filter: Option<&str>) -> Value {
    let filter_kind = kind_filter.and_then(parse_mod_kind);
    let entries: Vec<Value> = reg
        .entries()
        .values()
        .filter(|e| filter_kind.is_none_or(|k| e.manifest.kind == k))
        .map(|e| {
            json!({
                "id": e.manifest.id,
                "name": e.manifest.name,
                "kind": e.manifest.kind,
                "version": e.manifest.version,
                "entry": e.manifest.entry,
                "capabilities": e.manifest.capabilities,
                "minCoreVersion": e.manifest.min_core_version,
                "status": e.status,
                "rootDir": e.root_dir,
                "entryPath": e.entry_path,
            })
        })
        .collect();

    let include_custom_fx = filter_kind.is_none() || filter_kind == Some(ModKind::CustomFx);
    let custom_fx: Vec<Value> = if include_custom_fx {
        reg.custom_fx_assets().map(custom_fx_asset_json).collect()
    } else {
        Vec::new()
    };

    json!({
        "coreVersion": CORE_VERSION,
        "searchRoots": reg.search_roots(),
        "studios": {
            "photo": reg.studio_status(ModKind::Photo),
            "vector": reg.studio_status(ModKind::Vector),
            "develop": reg.studio_status(ModKind::Develop),
            "motion": reg.studio_status(ModKind::Motion),
            "sound": reg.studio_status(ModKind::Sound),
            "3d": reg.studio_status(ModKind::Studio3D),
            "anim2d": reg.studio_status(ModKind::Animate2D),
            "layout": reg.studio_status(ModKind::LayoutDeck),
            "nodelab": reg.studio_status(ModKind::NodeLab),
            "board": reg.studio_status(ModKind::Storyboard),
            "whiteboard": reg.studio_status(ModKind::Whiteboard),
            "typeforge": reg.studio_status(ModKind::TypeForge),
            "cartography": reg.studio_status(ModKind::Cartography),
            "assetvault": reg.studio_status(ModKind::AssetVault),
            "creatorpack": reg.studio_status(ModKind::CreatorPack),
            "docuforge": reg.studio_status(ModKind::DocuForge),
            "stagemap": reg.studio_status(ModKind::StageMap),
        },
        "entryCount": entries.len(),
        "entries": entries,
        "customFxCount": custom_fx.len(),
        "customFx": custom_fx,
        "diagnostics": reg.diagnostics(),
    })
}

/// Hot-reload `mods/custom-fx/` (and optionally refresh manifests or materialize starters).
pub fn mods_reload_custom_fx_json(reg: &mut ModRegistry, ensure_starters: bool, refresh_all: bool) -> Result<Value, AutomationError> {
    let report = if ensure_starters {
        reg.ensure_starter_custom_fx().map_err(|e| AutomationError::Other(format!("mods.reloadCustomFx: {e}")))?
    } else if refresh_all {
        reg.refresh()
    } else {
        reg.poll_custom_fx()
    };
    let custom_fx: Vec<Value> = reg.custom_fx_assets().map(custom_fx_asset_json).collect();
    Ok(json!({
        "hasChanges": report.has_changes(),
        "reload": report,
        "customFxCount": custom_fx.len(),
        "customFx": custom_fx,
        "diagnostics": reg.diagnostics(),
    }))
}

/// Validate and write a `.wgsl` shader or `.json` effect recipe into `mods/custom-fx/`, then hot-reload immediately.
pub fn mods_write_custom_fx_json(
    reg: &mut ModRegistry,
    filename: &str,
    content: &str,
    overwrite: bool,
) -> Result<Value, AutomationError> {
    let clean_name = validate_custom_fx_filename(filename)?;
    if content.len() > MAX_CUSTOM_FX_BYTES {
        return Err(AutomationError::BadRequest(format!(
            "custom-fx payload too large ({} bytes; max {MAX_CUSTOM_FX_BYTES})",
            content.len()
        )));
    }
    let is_json = clean_name.to_ascii_lowercase().ends_with(".json");
    if is_json {
        serde_json::from_str::<Value>(content)
            .map_err(|e| AutomationError::BadRequest(format!("invalid JSON custom-fx recipe `{clean_name}`: {e}")))?;
    } else if content.trim().is_empty() {
        return Err(AutomationError::BadRequest(format!("WGSL shader `{clean_name}` cannot be empty")));
    }

    let fx_dir = reg
        .search_roots()
        .first()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("mods"))
        .join("custom-fx");
    std::fs::create_dir_all(&fx_dir).map_err(|e| AutomationError::Other(format!("create custom-fx dir: {e}")))?;
    let target_path = fx_dir.join(clean_name);
    if !overwrite && target_path.exists() {
        return Err(AutomationError::BadRequest(format!(
            "custom-fx file `{clean_name}` already exists (pass overwrite: true to replace)"
        )));
    }
    std::fs::write(&target_path, content).map_err(|e| AutomationError::Other(format!("write custom-fx file: {e}")))?;

    let report = reg.poll_custom_fx();
    let loaded = reg.custom_fx_assets().find(|a| a.path == target_path).map(custom_fx_asset_json);
    Ok(json!({
        "filename": clean_name,
        "writtenPath": target_path,
        "reload": report,
        "asset": loaded,
    }))
}

fn validate_custom_fx_filename(filename: &str) -> Result<&str, AutomationError> {
    let name = filename.trim();
    if name.is_empty() || name.contains('/') || name.contains('\\') || name.contains("..") || name.contains('\0') {
        return Err(AutomationError::BadRequest(format!(
            "invalid custom-fx filename `{filename}`: must be a plain filename inside mods/custom-fx/"
        )));
    }
    let lower = name.to_ascii_lowercase();
    let valid_ext = lower.ends_with(".wgsl") || lower.ends_with(".json");
    let stem = name.rsplit_once('.').map_or("", |(s, _)| s);
    if !valid_ext || stem.is_empty() {
        return Err(AutomationError::BadRequest(format!(
            "invalid custom-fx filename `{filename}`: expected `<name>.wgsl` or `<name>.json`"
        )));
    }
    if !stem.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')) {
        return Err(AutomationError::BadRequest(format!(
            "invalid custom-fx filename `{filename}`: use ASCII letters, digits, `-`, `_`, or `.`"
        )));
    }
    Ok(name)
}

fn parse_mod_kind(s: &str) -> Option<ModKind> {
    match s.trim().to_ascii_lowercase().as_str() {
        "photo" => Some(ModKind::Photo),
        "vector" => Some(ModKind::Vector),
        "develop" | "light" | "raw" => Some(ModKind::Develop),
        "motion" => Some(ModKind::Motion),
        "sound" | "soundforge" | "audio" => Some(ModKind::Sound),
        "3d" | "studio3d" | "sculpt3d" => Some(ModKind::Studio3D),
        "anim2d" | "animate2d" | "2d" => Some(ModKind::Animate2D),
        "layout" | "layoutdeck" | "deck" => Some(ModKind::LayoutDeck),
        "nodelab" | "nodes" => Some(ModKind::NodeLab),
        "board" | "storyboard" => Some(ModKind::Storyboard),
        "whiteboard" | "explainer" => Some(ModKind::Whiteboard),
        "typeforge" | "font" | "typography" => Some(ModKind::TypeForge),
        "cartography" | "map" | "maps" => Some(ModKind::Cartography),
        "assetvault" | "vault" | "assets" => Some(ModKind::AssetVault),
        "creatorpack" | "creator-pack" | "creator" => Some(ModKind::CreatorPack),
        "docuforge" | "docu" | "documentary" => Some(ModKind::DocuForge),
        "stagemap" | "stage" | "projector" => Some(ModKind::StageMap),
        "custom-fx" | "custom_fx" | "customfx" => Some(ModKind::CustomFx),
        _ => None,
    }
}

fn custom_fx_asset_json(asset: &cocut_mods::CustomFxAsset) -> Value {
    json!({
        "id": asset.id,
        "name": asset.name,
        "kind": match asset.kind {
            CustomFxKind::WgslShader => "wgsl-shader",
            CustomFxKind::JsonRecipe => "json-recipe",
        },
        "path": asset.path,
        "modifiedNs": asset.modified_ns,
        "bytes": asset.source.len(),
        "recipe": asset.recipe,
        "warning": asset.warning,
    })
}

/// Stateful in-process sessions for CoCut Video's bundled studios (Storyboard & DocuForge) and craft superpowers.
pub struct V1McpState {
    pub storyboard: cocut_storyboard::Storyboard,
    pub docuforge: cocut_docuforge::DocuForgeSession,
    pub lookahead: LookaheadPreWarmer,
    pub walkie: WalkieTalkieDirector,
    pub tactile: TactileSoundEngine,
    pub camera: CinemaCameraRig,
    pub lighting: StudioLightingDesk,
    pub timelapse: CreationTimelapseRecorder,
    pub multiverse: MultiverseTree,
    pub macros: Vec<CrossStudioMacro>,
    pub colab: ColabGpuBurstClient,
    pub governor: IdleStudioGovernor,
    pub snapshot_dir: PathBuf,
    pub store_dir: PathBuf,
}

impl Default for V1McpState {
    fn default() -> Self {
        let base = std::env::temp_dir().join("cocut-v1-mcp");
        Self {
            storyboard: cocut_storyboard::Storyboard::default(),
            docuforge: cocut_docuforge::DocuForgeSession::default(),
            lookahead: LookaheadPreWarmer::new(LookaheadConfig::default()),
            walkie: WalkieTalkieDirector::new(),
            tactile: TactileSoundEngine::new(TactileProfile::QuietLuxury),
            camera: CinemaCameraRig::new(CameraMovePreset::CraneJibSweep, LensProfile::Prime50mm),
            lighting: StudioLightingDesk::default_three_point(),
            timelapse: CreationTimelapseRecorder::new(TimelapseConfig::default()),
            multiverse: MultiverseTree::new("main", r#"{"version":"1.0.0"}"#, 0),
            macros: Vec::new(),
            colab: ColabGpuBurstClient::default_local(),
            governor: IdleStudioGovernor::new(Duration::from_secs(90)),
            snapshot_dir: base.join("snapshots"),
            store_dir: base.join("mod-store"),
        }
    }
}

/// Dispatch a command to CoCut Video's bundled studios (`storyboard`, `docuforge`).
/// Studios moved to sister apps return a clear error directing users to CoCut Canvas / CoCut 3D.
pub fn execute_v2_studio_command(
    state: &mut V1McpState,
    studio: &str,
    command: &str,
    params: Value,
) -> Result<Value, AutomationError> {
    let key = studio.trim().to_ascii_lowercase();
    let res = match key.as_str() {
        "storyboard" | "board" => {
            if command == "list" || command == "board.listCommands" {
                Ok(cocut_storyboard::commands::list_board_commands())
            } else {
                cocut_storyboard::commands::execute_board_command(&mut state.storyboard, command, params)
            }
        }
        "docuforge" => {
            if command == "list" || command == "docu.listCommands" {
                Ok(cocut_docuforge::commands::list_studio_commands())
            } else {
                cocut_docuforge::commands::execute_studio_command(&mut state.docuforge, command, params)
            }
        }
        "soundforge" | "sound" | "scene3d" | "sculpt3d" | "3d" | "animate2d" | "anim2d" | "layoutdeck" | "layout" | "nodelab" | "stagemap" => {
            return Err(AutomationError::BadRequest(format!(
                "studio `{key}` moved to CoCut Canvas / CoCut 3D"
            )));
        }
        other => return Err(AutomationError::BadRequest(format!("unknown studio `{other}`"))),
    };
    res.map_err(AutomationError::BadRequest)
}

/// Dispatch a command for sister-app studios that moved to CoCut Canvas / CoCut 3D.
pub fn execute_v1_studio_command(
    _state: &mut V1McpState,
    studio: &str,
    _command: &str,
    _params: Value,
) -> Result<Value, AutomationError> {
    let key = studio.trim().to_ascii_lowercase();
    match key.as_str() {
        "whiteboard" | "typeforge" | "cartography" | "assetvault" | "creatorpack" => Err(
            AutomationError::BadRequest(format!("studio `{key}` moved to CoCut Canvas / CoCut 3D")),
        ),
        other => Err(AutomationError::BadRequest(format!("unknown studio `{other}`"))),
    }
}

/// Dispatch a v1.0 Craft Superpower or Platform action (`cinema_camera`, `lighting_desk`, `tactile_sfx`, etc.).
pub fn execute_craft_superpower(
    state: &mut V1McpState,
    feature: &str,
    action: &str,
    params: &Value,
) -> Result<Value, AutomationError> {
    let f = feature.trim().to_ascii_lowercase().replace('-', "_");
    let act = action.trim().to_ascii_lowercase();
    match f.as_str() {
        "cinema_camera" | "craft.cinemacamera" => run_cinema_camera(state, &act, params),
        "lighting_desk" | "craft.lightingdesk" => run_lighting_desk(state, &act, params),
        "tactile_sfx" | "craft.tactilesfx" => run_tactile_sfx(state, &act, params),
        "timelapse" | "craft.timelapse" => Ok(run_timelapse(state)),
        "before_after_wipe" | "craft.beforeafterwipe" => run_before_after_wipe(params),
        "visual_dna_cloner" | "craft.visualdnacloner" => run_visual_dna(params),
        "multiverse_branching" | "craft.multiversebranching" => run_multiverse(state, &act, params),
        "macro_automator" | "craft.macroautomator" => run_macro_automator(state, &act, params),
        "colab_gpu_burst" | "craft.colabgpuburst" => run_colab_burst(state, params),
        "project_health_check" | "craft.projecthealthcheck" => run_health_check(&act, params),
        "mod_store" | "craft.modstore" => run_mod_store(state, &act, params),
        "crash_shield_snapshots" | "craft.crashshieldsnapshots" => run_crash_shield(state, &act, params),
        "hw_accel" | "craft.hwaccel" => Ok(run_hw_accel(params)),
        "perf_engine" | "craft.perfengine" => Ok(run_perf_engine(state)),
        "templates" => Ok(json!({ "templates": StarterTemplateCatalog::default_catalog().all() })),
        "walkie_director" | "craft.walkiedirector" => run_walkie_director(state, &act, params),
        "multi_format_redirector" | "craft.multiformatredirector" => run_multi_format_redirector(params),
        "lookahead_prewarmer" | "craft.lookaheadprewarmer" => Ok(run_lookahead_prewarmer(state, &act, params)),
        "copy_ninja" | "craft.copyninja" => run_copy_ninja(&act, params),
        "autonomous_cut_loop" | "craft.autonomouscutloop" => run_autonomous_cut_loop(params),
        "ghost_cloak" | "craft.ghostcloak" => run_ghost_cloak(&act, params),
        other => Err(AutomationError::BadRequest(format!(
            "unknown craft superpower `{other}`; expected cinema_camera, lighting_desk, tactile_sfx, timelapse, before_after_wipe, visual_dna_cloner, multiverse_branching, macro_automator, colab_gpu_burst, project_health_check, mod_store, crash_shield_snapshots, hw_accel, perf_engine, templates, walkie_director, multi_format_redirector, lookahead_prewarmer, copy_ninja, autonomous_cut_loop, or ghost_cloak"
        ))),
    }
}

fn parse_camera_preset(s: &str) -> CameraMovePreset {
    match s.to_ascii_lowercase().as_str() {
        "handheld" | "handheld_breath" => CameraMovePreset::HandheldBreath,
        "dolly_zoom" | "vertigo" => CameraMovePreset::DollyZoomVertigo,
        "orbit" | "orbit_360" => CameraMovePreset::Orbit360,
        "whip_pan" => CameraMovePreset::WhipPanTransition,
        "rack_focus" => CameraMovePreset::RackFocusPull,
        "static" | "locked" => CameraMovePreset::StaticLocked,
        _ => CameraMovePreset::CraneJibSweep,
    }
}

fn parse_lens_profile(s: &str) -> LensProfile {
    match s.to_ascii_lowercase().as_str() {
        "35mm" | "prime35mm" => LensProfile::Prime35mm,
        "85mm" | "portrait85mm" => LensProfile::Portrait85mm,
        "anamorphic" | "40mm_2x" => LensProfile::Anamorphic40mm2x,
        _ => LensProfile::Prime50mm,
    }
}

fn run_cinema_camera(state: &mut V1McpState, action: &str, params: &Value) -> Result<Value, AutomationError> {
    if let Some(p) = params.get("preset").and_then(Value::as_str) {
        let lens = params.get("lens").and_then(Value::as_str).map(parse_lens_profile).unwrap_or(state.camera.lens);
        state.camera = CinemaCameraRig::new(parse_camera_preset(p), lens);
    }
    if action == "sample_path" {
        let count = params.get("frames").and_then(Value::as_u64).unwrap_or(12).clamp(1, 240) as usize;
        return Ok(json!({ "preset": state.camera.preset, "lens": state.camera.lens, "poses": state.camera.sample_path(count) }));
    }
    let t = params.get("time_s").and_then(Value::as_f64).unwrap_or(0.5) as f32;
    let pose = state.camera.evaluate(t);
    Ok(json!({
        "preset": state.camera.preset,
        "lens": state.camera.lens,
        "fovDeg": state.camera.lens.horizontal_fov_deg(),
        "pose": pose,
        "presets": ["handheld_breath", "dolly_zoom_vertigo", "crane_jib_sweep", "orbit_360", "whip_pan_transition", "rack_focus_pull", "static_locked"],
    }))
}

fn run_lighting_desk(state: &mut V1McpState, action: &str, params: &Value) -> Result<Value, AutomationError> {
    match action {
        "kelvin_to_rgb" => {
            let k = params.get("kelvin").and_then(Value::as_f64).unwrap_or(5600.0) as f32;
            Ok(json!({ "kelvin": k, "linearRgb": kelvin_to_linear_rgb(k) }))
        }
        "add_light" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("Rim Light");
            let kind = match params.get("kind").and_then(Value::as_str).unwrap_or("rim") {
                "key" => LightKind::KeySoftbox,
                "tube" => LightKind::TubePractical,
                "bounce" => LightKind::BounceFill,
                _ => LightKind::RimStrip,
            };
            let kelvin = params.get("kelvin").and_then(Value::as_f64).unwrap_or(5600.0) as f32;
            let id = state.lighting.add_light(StudioLight::new(0, name, kind, kelvin));
            Ok(json!({ "addedLightId": id, "lightCount": state.lighting.lights().len() }))
        }
        "move_light" => {
            let id = params.get("id").and_then(Value::as_u64).unwrap_or(1) as u32;
            let x = params.get("x").and_then(Value::as_f64).unwrap_or(0.5) as f32;
            let y = params.get("y").and_then(Value::as_f64).unwrap_or(0.5) as f32;
            Ok(json!({ "moved": state.lighting.move_light(id, x, y), "id": id, "x": x, "y": y }))
        }
        "shade_point" => {
            let px = params.get("x").and_then(Value::as_f64).unwrap_or(0.5) as f32;
            let py = params.get("y").and_then(Value::as_f64).unwrap_or(0.5) as f32;
            let rgb = state.lighting.shade_point(px, py, [0.0, 0.0, 1.0]);
            Ok(json!({ "shadedLinearRgb": rgb }))
        }
        _ => Ok(json!({ "lightCount": state.lighting.lights().len(), "lights": state.lighting.lights() })),
    }
}

fn run_tactile_sfx(state: &mut V1McpState, action: &str, params: &Value) -> Result<Value, AutomationError> {
    if action == "set_profile" {
        let prof = match params.get("profile").and_then(Value::as_str).unwrap_or("quiet_luxury") {
            "precision_camera" | "camera" => TactileProfile::PrecisionCamera,
            "silent" | "off" => TactileProfile::Silent,
            _ => TactileProfile::QuietLuxury,
        };
        state.tactile.set_profile(prof);
    }
    if let Some(gain) = params.get("gain_dbfs").and_then(Value::as_f64) {
        state.tactile.set_master_gain_dbfs(gain as f32);
    }
    if action == "trigger" {
        let cue = match params.get("cue").and_then(Value::as_str).unwrap_or("click") {
            "detent" => TactileCue::CameraDialDetent,
            "snap" => TactileCue::MagneticSnap,
            "cut" => TactileCue::PrecisionCut,
            "morph" => TactileCue::StudioMorph,
            "chime" => TactileCue::RenderCompleteChime,
            "health_pass" => TactileCue::HealthCheckPass,
            _ => TactileCue::SoftMechanicalClick,
        };
        let now_ms = params.get("now_ms").and_then(Value::as_u64).unwrap_or(1_000);
        let samples = state.tactile.trigger_mono(cue, now_ms);
        return Ok(json!({
            "triggered": samples.is_some(),
            "sampleCount": samples.map_or(0, |s| s.len()),
            "profile": state.tactile.profile(),
            "masterGainDbfs": state.tactile.master_gain_dbfs(),
        }));
    }
    Ok(json!({
        "profile": state.tactile.profile(),
        "masterGainDbfs": state.tactile.master_gain_dbfs(),
        "cues": ["camera_dial_detent", "soft_mechanical_click", "magnetic_snap", "precision_cut", "studio_morph", "render_complete_chime", "health_check_pass"],
    }))
}

fn run_timelapse(state: &V1McpState) -> Value {
    json!({
        "snapshotCount": state.timelapse.len(),
        "hasTimelapse": state.timelapse.has_timelapse(),
        "decimationFactor": state.timelapse.decimation_factor(),
        "memoryBytes": state.timelapse.memory_bytes(),
        "durations": ["15s", "30s", "60s"],
    })
}

fn run_before_after_wipe(params: &Value) -> Result<Value, AutomationError> {
    let w = params.get("width").and_then(Value::as_u64).unwrap_or(32).clamp(2, 256) as u32;
    let h = params.get("height").and_then(Value::as_u64).unwrap_or(32).clamp(2, 256) as u32;
    let duration_secs = params.get("duration_secs").and_then(Value::as_f64).unwrap_or(0.5) as f32;
    let before = RgbaFrame::filled(w, h, [28, 32, 42, 255]).map_err(|e| AutomationError::Other(e.to_string()))?;
    let after = RgbaFrame::filled(w, h, [59, 130, 246, 255]).map_err(|e| AutomationError::Other(e.to_string()))?;
    let style = WipeStyle { fps: 12, duration_secs, ..WipeStyle::default() };
    let frames = render_before_after_wipe(&before, &after, &style)
        .map_err(|e| AutomationError::Other(e.to_string()))?;
    Ok(json!({ "width": w, "height": h, "frameCount": frames.len(), "dividerWidthPx": style.divider_width_px }))
}

fn run_visual_dna(params: &Value) -> Result<Value, AutomationError> {
    let w = params.get("width").and_then(Value::as_u64).unwrap_or(16).clamp(4, 128) as u32;
    let h = params.get("height").and_then(Value::as_u64).unwrap_or(16).clamp(4, 128) as u32;
    let frame = RgbaFrame::filled(w, h, [64, 96, 148, 255]).map_err(|e| AutomationError::Other(e.to_string()))?;
    let profile = VisualDnaCloner::extract(&frame, &[0.5, 1.0, 1.75, 2.4])
        .map_err(|e| AutomationError::Other(e.to_string()))?;
    Ok(json!({ "dna": profile }))
}

fn run_multiverse(state: &mut V1McpState, action: &str, params: &Value) -> Result<Value, AutomationError> {
    match action {
        "fork" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("alt-cut");
            let state_json = params.get("state_json").and_then(Value::as_str).unwrap_or("{}");
            let id = state.multiverse.fork_branch(name, state_json, 1_000);
            Ok(json!({ "forkedBranchId": id, "activeBranchId": state.multiverse.active_id() }))
        }
        "switch" => {
            let id = params.get("branch_id").and_then(Value::as_u64).unwrap_or(0);
            let node = state.multiverse.switch_branch(id).map_err(|e| AutomationError::BadRequest(e.to_string()))?;
            Ok(json!({ "activeBranch": node }))
        }
        "compare_ab" => {
            let left = params.get("left_id").and_then(Value::as_u64).unwrap_or(1);
            let right = params.get("right_id").and_then(Value::as_u64).unwrap_or(state.multiverse.active_id());
            let cmp = state.multiverse.compare_ab(left, right).map_err(|e| AutomationError::BadRequest(e.to_string()))?;
            Ok(json!({ "comparison": cmp }))
        }
        "merge" => {
            let src = params.get("source_id").and_then(Value::as_u64).unwrap_or(state.multiverse.active_id());
            let dst = params.get("target_id").and_then(Value::as_u64).unwrap_or(1);
            let node = state.multiverse.merge_branch(src, dst).map_err(|e| AutomationError::BadRequest(e.to_string()))?;
            Ok(json!({ "mergedBranch": node }))
        }
        _ => Ok(json!({ "activeBranchId": state.multiverse.active_id(), "branches": state.multiverse.list() })),
    }
}

fn run_macro_automator(state: &mut V1McpState, action: &str, params: &Value) -> Result<Value, AutomationError> {
    if action == "record" {
        let name = params.get("name").and_then(Value::as_str).unwrap_or("social-polish");
        let desc = params.get("description").and_then(Value::as_str).unwrap_or("Cross-studio macro pipeline");
        let mut mac = CrossStudioMacro::new(name, desc);
        let mut audio_params = std::collections::BTreeMap::new();
        audio_params.insert("targetLufs".to_string(), "-14".to_string());
        let mut film_params = std::collections::BTreeMap::new();
        film_params.insert("stock".to_string(), "Portra400".to_string());
        mac.record_step("edit", "edit.audioMaster", audio_params);
        mac.record_step("develop", "light.filmEmulate", film_params);
        mac.validate().map_err(|e| AutomationError::BadRequest(e.to_string()))?;
        state.macros.push(mac.clone());
        return Ok(json!({ "recorded": mac, "macroCount": state.macros.len() }));
    }
    Ok(json!({ "macroCount": state.macros.len(), "macros": state.macros }))
}

fn run_colab_burst(state: &V1McpState, params: &Value) -> Result<Value, AutomationError> {
    let tier = match params.get("tier").and_then(Value::as_str).unwrap_or("l4") {
        "a100" | "A100" => GpuTier::A100,
        _ => GpuTier::L4,
    };
    let req = BurstJobRequest {
        job_id: params.get("job_id").and_then(Value::as_str).unwrap_or("job-1").to_string(),
        kind: BurstJobKind::DenoisePass,
        gpu_tier: tier,
        payload_json: "{}".to_string(),
        timeout_secs: 120,
    };
    let payload = state.colab.serialize_request(&req).map_err(|e| AutomationError::Other(e.to_string()))?;
    let fallback = state.colab.fallback_response(&req, "local-offline-mode");
    Ok(json!({
        "submitUrl": state.colab.build_submit_url(),
        "requestPayload": payload,
        "fallback": fallback,
    }))
}

fn run_health_check(action: &str, params: &Value) -> Result<Value, AutomationError> {
    let mut input: ProjectHealthInput = match params.get("input") {
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| AutomationError::BadRequest(e.to_string()))?,
        None => ProjectHealthInput {
            true_peak_dbfs: -0.3,
            ..ProjectHealthInput::default()
        },
    };
    let inspector = ProjectHealthInspector::default();
    let report = if action == "fix_all" {
        inspector.fix_all(&mut input)
    } else {
        inspector.inspect(&input)
    };
    Ok(json!({ "report": report }))
}

fn run_mod_store(state: &V1McpState, action: &str, params: &Value) -> Result<Value, AutomationError> {
    let mut catalog = ModStoreCatalog::new(&state.store_dir).map_err(|e| AutomationError::Other(e.to_string()))?;
    match action {
        "install" => {
            let id = params.get("id").and_then(Value::as_str).unwrap_or("cocut.studio.whiteboard");
            let entry = catalog.install_mod(id, 1_000).map_err(|e| AutomationError::BadRequest(e.to_string()))?;
            Ok(json!({ "installed": entry, "activeRamBudgetMb": catalog.active_ram_budget_mb() }))
        }
        "enable" => {
            let id = params.get("id").and_then(Value::as_str).unwrap_or("cocut.studio.whiteboard");
            catalog.enable_mod(id).map_err(|e| AutomationError::BadRequest(e.to_string()))?;
            Ok(json!({ "enabled": id, "activeRamBudgetMb": catalog.active_ram_budget_mb() }))
        }
        "disable" => {
            let id = params.get("id").and_then(Value::as_str).unwrap_or("cocut.studio.whiteboard");
            catalog.disable_mod(id).map_err(|e| AutomationError::BadRequest(e.to_string()))?;
            Ok(json!({ "disabled": id, "activeRamBudgetMb": catalog.active_ram_budget_mb() }))
        }
        "uninstall" => {
            let id = params.get("id").and_then(Value::as_str).unwrap_or("cocut.studio.whiteboard");
            let removed = catalog.uninstall_mod(id).map_err(|e| AutomationError::BadRequest(e.to_string()))?;
            Ok(json!({ "uninstalled": id, "removed": removed }))
        }
        "delta_manifest" => {
            let old_bytes = b"cocut-v1-base-binary-payload";
            let new_bytes = b"cocut-v1-updated-binary-payload";
            let new_m = DeltaManifest::from_bytes("1.0.0", new_bytes);
            let patch = compute_delta(old_bytes, &new_m, new_bytes)
                .map_err(|e| AutomationError::Other(e.to_string()))?;
            Ok(json!({ "manifest": new_m, "downloadBytes": patch.download_bytes(), "savingsRatio": patch.savings_ratio() }))
        }
        "file_assoc" => {
            let bundle = generate_file_assoc_bundle(&FileAssocSpec::cocut_default("CoCut.exe"));
            Ok(json!({ "bundle": bundle }))
        }
        _ => Ok(json!({
            "itemCount": catalog.official_items().len(),
            "items": catalog.official_items(),
            "installedCount": catalog.state().installed.len(),
            "activeRamBudgetMb": catalog.active_ram_budget_mb(),
            "totalDiskMb": catalog.total_installed_disk_mb(),
        })),
    }
}

fn run_crash_shield(state: &V1McpState, action: &str, params: &Value) -> Result<Value, AutomationError> {
    let mut tm = SnapshotTimeMachine::new(&state.snapshot_dir).map_err(|e| AutomationError::Other(e.to_string()))?;
    match action {
        "create" => {
            let label = params.get("label").and_then(Value::as_str).unwrap_or("Milestone");
            let doc = params.get("state").cloned().unwrap_or_else(|| json!({ "name": "CoCut Project" }));
            let meta = tm.create_snapshot(label, &doc, 1_000, 1).map_err(|e| AutomationError::Other(e.to_string()))?;
            Ok(json!({ "snapshot": meta }))
        }
        "diff" => {
            let from_id = params.get("from_id").and_then(Value::as_str).unwrap_or("");
            let to_id = params.get("to_id").and_then(Value::as_str).unwrap_or("");
            let diff = tm.diff_summary(from_id, to_id).map_err(|e| AutomationError::BadRequest(e.to_string()))?;
            Ok(json!({ "diff": diff }))
        }
        "rollback" => {
            let id = params.get("id").and_then(Value::as_str).unwrap_or("");
            let doc = tm.rollback_to_snapshot(id).map_err(|e| AutomationError::BadRequest(e.to_string()))?;
            Ok(json!({ "restoredState": doc }))
        }
        "delete" => {
            let id = params.get("id").and_then(Value::as_str).unwrap_or("");
            let deleted = tm.delete_snapshot(id).map_err(|e| AutomationError::BadRequest(e.to_string()))?;
            Ok(json!({ "deleted": deleted }))
        }
        _ => {
            let list = tm.list_snapshots().map_err(|e| AutomationError::Other(e.to_string()))?;
            Ok(json!({ "count": list.len(), "snapshots": list }))
        }
    }
}

fn run_hw_accel(params: &Value) -> Value {
    let caps = HwDeviceCapabilities::probe();
    let duration_secs = params.get("duration_secs").and_then(Value::as_f64).unwrap_or(60.0);
    let plan = MultiDeliverablePlan::creator_pack(
        std::path::Path::new("exports"),
        "cocut-v1-master",
        EncodeSpeedProfile::BalancedStudio,
        caps.best_backend(),
    );
    json!({
        "capabilities": caps,
        "recommendedBackend": caps.best_backend().display_name(),
        "deliverableJobs": plan.job_count(),
        "estimatedTotalEncodeSeconds": plan.estimate_total_encode_seconds(duration_secs),
    })
}

fn run_perf_engine(state: &mut V1McpState) -> Value {
    let signals = state.governor.poll_unload_signals(120_000);
    json!({
        "tileSizePx": TILE_SIZE,
        "memoryCeilingBytes": DEFAULT_MEMORY_CEILING_BYTES,
        "memoryCeilingMb": DEFAULT_MEMORY_CEILING_BYTES / (1024 * 1024),
        "targetFrameBudgetUs": TARGET_FRAME_BUDGET_US,
        "defaultLookaheadSeconds": DEFAULT_LOOKAHEAD_SECONDS,
        "idleUnloadSignals": signals,
    })
}

fn run_walkie_director(state: &mut V1McpState, action: &str, params: &Value) -> Result<Value, AutomationError> {
    let now_ms = params.get("now_ms").and_then(Value::as_u64).unwrap_or(1_000);
    match action {
        "begin" => {
            let snap = WalkieSessionSnapshot {
                playhead_sec: params.get("playhead_sec").and_then(Value::as_f64).unwrap_or(0.0),
                hovered_layer_id: params.get("hovered_layer_id").and_then(Value::as_str).map(ToOwned::to_owned),
                hovered_clip_id: params.get("hovered_clip_id").and_then(Value::as_str).map(ToOwned::to_owned),
                active_studio: params.get("active_studio").and_then(Value::as_str).unwrap_or("edit").to_string(),
                in_out_range: params
                    .get("in_out_range")
                    .and_then(Value::as_array)
                    .and_then(|a| Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?))),
                is_playing: params.get("is_playing").and_then(Value::as_bool).unwrap_or(false),
            };
            state.walkie.begin_hold(snap, now_ms).map_err(|e| AutomationError::BadRequest(e.to_string()))?;
            Ok(json!({ "holding": true, "snapshot": state.walkie.active_snapshot() }))
        }
        "chunk" => {
            let text = params.get("text").and_then(Value::as_str).unwrap_or("");
            state.walkie.push_transcript_chunk(text).map_err(|e| AutomationError::BadRequest(e.to_string()))?;
            Ok(json!({ "holding": state.walkie.is_holding(), "pushed": text }))
        }
        "dispatch" => {
            let ticket = state.walkie.release_and_dispatch(now_ms).map_err(|e| AutomationError::BadRequest(e.to_string()))?;
            Ok(json!({ "dispatched": ticket }))
        }
        "history" => Ok(json!({ "history": state.walkie.history() })),
        _ => Ok(json!({
            "holding": state.walkie.is_holding(),
            "activeSnapshot": state.walkie.active_snapshot(),
            "historyCount": state.walkie.history().len(),
        })),
    }
}

fn run_multi_format_redirector(params: &Value) -> Result<Value, AutomationError> {
    let spec: MasterSceneSpec = match params.get("spec") {
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| AutomationError::BadRequest(e.to_string()))?,
        None => MasterSceneSpec::default(),
    };
    let plans = MultiFormatRedirector::redirect_all_12(&spec);
    Ok(json!({ "layoutCount": plans.len(), "layouts": plans }))
}

fn run_lookahead_prewarmer(state: &mut V1McpState, action: &str, params: &Value) -> Value {
    match action {
        "set_focus" => {
            let playhead = params.get("playhead_sec").and_then(Value::as_f64).unwrap_or(0.0);
            let velocity = params.get("velocity").and_then(Value::as_f64).unwrap_or(1.0);
            let target = params.get("agent_target_sec").and_then(Value::as_f64);
            state.lookahead.set_focus(playhead, velocity, target);
        }
        "trim" => state.lookahead.trim_to_budget(),
        _ => {}
    }
    let count = params.get("count").and_then(Value::as_u64).unwrap_or(16).clamp(1, 240) as usize;
    json!({
        "defaultLookaheadSeconds": DEFAULT_LOOKAHEAD_SECONDS,
        "plannedFrames": state.lookahead.plan_frame_indices(count),
        "stats": state.lookahead.stats(),
    })
}

fn run_copy_ninja(action: &str, params: &Value) -> Result<Value, AutomationError> {
    let w = params.get("width").and_then(Value::as_u64).unwrap_or(32).clamp(8, 128) as u32;
    let h = params.get("height").and_then(Value::as_u64).unwrap_or(32).clamp(8, 128) as u32;
    let fps = params.get("fps").and_then(Value::as_f64).unwrap_or(24.0);
    let f0 = RgbaFrame::filled(w, h, [28, 36, 56, 255]).map_err(|e| AutomationError::Other(e.to_string()))?;
    let f1 = RgbaFrame::filled(w, h, [180, 120, 72, 255]).map_err(|e| AutomationError::Other(e.to_string()))?;
    let f2 = RgbaFrame::filled(w, h, [40, 80, 160, 255]).map_err(|e| AutomationError::Other(e.to_string()))?;
    let mut pcm = vec![0.0_f32; 4800];
    if pcm.len() > 200 {
        pcm[100] = 0.9;
        pcm[101] = -0.9;
    }
    let bp = CopyNinjaExtractor::extract_dna(&[f0.clone(), f1, f2], &pcm, 48_000, fps)
        .map_err(|e| AutomationError::Other(e.to_string()))?;
    if action == "apply" {
        let applied = CopyNinjaExtractor::apply_blueprint_to_frame(&f0, &bp, 0.25)
            .map_err(|e| AutomationError::Other(e.to_string()))?;
        return Ok(json!({ "blueprint": bp, "appliedWidth": applied.width, "appliedHeight": applied.height }));
    }
    Ok(json!({ "blueprint": bp }))
}

fn run_autonomous_cut_loop(params: &Value) -> Result<Value, AutomationError> {
    let initial: CutCandidateMetrics = match params.get("metrics") {
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| AutomationError::BadRequest(e.to_string()))?,
        None => CutCandidateMetrics {
            contrast_ratio: 2.8,
            face_overlap_ratio: 0.18,
            black_gap_frames: 2,
            lufs_integrated: -18.5,
            pacing_asl_sec: 4.1,
            target_asl_sec: 2.0,
            hook_energy: 0.45,
        },
    };
    let rounds = params.get("max_rounds").and_then(Value::as_u64).unwrap_or(5).clamp(1, 12) as usize;
    let res = AutonomousCutLoop::run_refinement_loop(initial, rounds);
    Ok(json!({
        "initialScore": res.initial_score,
        "finalScore": res.final_score,
        "winningBranchId": res.winning_branch_id,
        "converged": res.converged,
        "roundCount": res.iterations.len(),
        "finalMetrics": res.final_metrics,
        "iterations": res.iterations,
    }))
}

fn run_ghost_cloak(action: &str, params: &Value) -> Result<Value, AutomationError> {
    match action {
        "scrub" => {
            let input = params.get("text").and_then(Value::as_str).unwrap_or("Creator: Adobe Premiere C:\\Users\\alice\\video.mp4");
            let (clean, report) = GhostCloakEngine::scrub_metadata_bytes(input.as_bytes());
            Ok(json!({ "scrubbedText": String::from_utf8_lossy(&clean), "report": report }))
        }
        "seal" | "verify" => {
            let w = params.get("width").and_then(Value::as_u64).unwrap_or(64).clamp(16, 256) as u32;
            let h = params.get("height").and_then(Value::as_u64).unwrap_or(64).clamp(16, 256) as u32;
            let key = params.get("owner_key").and_then(Value::as_str).unwrap_or("cocut-owner-key");
            let project_id = params.get("project_id").and_then(Value::as_str).unwrap_or("proj-v11");
            let base = RgbaFrame::filled(w, h, [96, 112, 138, 255]).map_err(|e| AutomationError::Other(e.to_string()))?;
            let (sealed, receipt) = GhostCloakEngine::embed_ownership_seal(&base, key, project_id)
                .map_err(|e| AutomationError::Other(e.to_string()))?;
            let corr = GhostCloakEngine::verify_ownership_seal(&sealed, key, project_id)
                .map_err(|e| AutomationError::Other(e.to_string()))?;
            Ok(json!({ "receipt": receipt, "verifiedCorrelation": corr }))
        }
        _ => Ok(json!({ "actions": ["scrub", "seal", "verify"] })),
    }
}
