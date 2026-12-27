//! Safe hardware-accelerated encoding discovery, speed profiles, and multi-deliverable export plans.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Supported hardware (and SIMD software fallback) video encoding backends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HwAccelBackend {
    MediaFoundationQsv,
    Nvenc,
    Amf,
    VideoToolbox,
    Vaapi,
    SoftwareSimdFallback,
}

impl HwAccelBackend {
    /// Human-readable backend name for UI badges and export reports.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::MediaFoundationQsv => "MediaFoundation / Intel QSV",
            Self::Nvenc => "NVIDIA NVENC",
            Self::Amf => "AMD AMF",
            Self::VideoToolbox => "Apple VideoToolbox",
            Self::Vaapi => "Linux VA-API",
            Self::SoftwareSimdFallback => "Software SIMD",
        }
    }

    /// True when encoding is offloaded to dedicated media silicon.
    pub const fn is_hardware(self) -> bool {
        !matches!(self, Self::SoftwareSimdFallback)
    }

    /// Codecs typically supported by this backend.
    pub const fn preferred_codecs(self) -> &'static [&'static str] {
        match self {
            Self::MediaFoundationQsv => &["h264", "hevc", "av1"],
            Self::Nvenc => &["h264", "hevc", "av1"],
            Self::Amf => &["h264", "hevc", "av1"],
            Self::VideoToolbox => &["h264", "hevc", "prores"],
            Self::Vaapi => &["h264", "hevc", "vp9", "av1"],
            Self::SoftwareSimdFallback => &["h264", "hevc", "vp9", "prores"],
        }
    }

    /// Approximate throughput multiplier relative to single-pass baseline software encoding.
    pub const fn estimated_speed_multiplier(self) -> f32 {
        match self {
            Self::Nvenc | Self::VideoToolbox => 5.5,
            Self::MediaFoundationQsv | Self::Amf => 4.8,
            Self::Vaapi => 4.0,
            Self::SoftwareSimdFallback => 1.0,
        }
    }
}

/// Result of safely probing available hardware video encoders (no FFI or `unsafe`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HwDeviceCapabilities {
    pub available_backends: Vec<HwAccelBackend>,
    pub recommended: HwAccelBackend,
    pub logical_cpus: usize,
    pub platform: String,
    pub notes: Vec<String>,
}

/// Concrete FFmpeg encoder dispatch plan selected for a backend, codec, and speed profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HwEncoderDispatchPlan {
    pub backend: HwAccelBackend,
    pub codec: String,
    pub ffmpeg_encoder: String,
    pub args: Vec<String>,
    pub estimated_bitrate_kbps: u32,
    pub estimated_speed_multiplier: f32,
    pub fallback_to_software: bool,
    pub notes: Vec<String>,
}

/// Normalize user-supplied codec aliases into canonical lowercase codec ids.
fn normalize_codec(codec: &str) -> String {
    match codec.trim().to_ascii_lowercase().as_str() {
        "h264" | "h.264" | "avc" | "avc1" => "h264".into(),
        "hevc" | "h265" | "h.265" | "hev1" | "hvc1" => "hevc".into(),
        "av1" | "av01" => "av1".into(),
        "vp9" | "vp09" => "vp9".into(),
        "prores" => "prores".into(),
        other => other.into(),
    }
}

fn nvenc_encoder(codec: &str, profile: EncodeSpeedProfile, cq: &str, bv: &str) -> Option<(&'static str, Vec<String>)> {
    let preset = match (codec, profile) {
        ("av1", EncodeSpeedProfile::Speed5x) => "p2",
        ("av1", EncodeSpeedProfile::ArchivalMaster) => "p6",
        (_, EncodeSpeedProfile::Speed5x) => "p1",
        (_, EncodeSpeedProfile::BalancedStudio) => "p4",
        (_, EncodeSpeedProfile::ArchivalMaster) => "p7",
    };
    let mut args = vec!["-preset".into(), preset.into(), "-rc".into(), "vbr".into(), "-cq".into(), cq.into(), "-b:v".into(), bv.into()];
    let enc = match codec {
        "h264" => {
            args.extend(["-pix_fmt".into(), "yuv420p".into()]);
            "h264_nvenc"
        }
        "hevc" => {
            let pix = if matches!(profile, EncodeSpeedProfile::ArchivalMaster) { "p010le" } else { "yuv420p" };
            args.extend(["-pix_fmt".into(), pix.into()]);
            "hevc_nvenc"
        }
        "av1" => "av1_nvenc",
        _ => return None,
    };
    Some((enc, args))
}

fn qsv_encoder(codec: &str, profile: EncodeSpeedProfile, cq: &str, bv: &str) -> Option<(&'static str, Vec<String>)> {
    let enc = match codec {
        "h264" => "h264_qsv",
        "hevc" => "hevc_qsv",
        "av1" => "av1_qsv",
        _ => return None,
    };
    let preset = match profile {
        EncodeSpeedProfile::Speed5x => "veryfast",
        EncodeSpeedProfile::BalancedStudio => "medium",
        EncodeSpeedProfile::ArchivalMaster => "veryslow",
    };
    Some((enc, vec!["-preset".into(), preset.into(), "-global_quality".into(), cq.into(), "-b:v".into(), bv.into()]))
}

fn amf_encoder(codec: &str, profile: EncodeSpeedProfile, bv: &str) -> Option<(&'static str, Vec<String>)> {
    let quality = match profile {
        EncodeSpeedProfile::Speed5x => "speed",
        EncodeSpeedProfile::BalancedStudio => "balanced",
        EncodeSpeedProfile::ArchivalMaster => "quality",
    };
    let mut args = vec!["-quality".into(), quality.into()];
    let enc = match codec {
        "h264" => {
            args.extend(["-rc".into(), "vbr_peak".into()]);
            "h264_amf"
        }
        "hevc" => {
            args.extend(["-rc".into(), "vbr_peak".into()]);
            "hevc_amf"
        }
        "av1" => "av1_amf",
        _ => return None,
    };
    args.extend(["-b:v".into(), bv.into()]);
    Some((enc, args))
}

fn vaapi_encoder(codec: &str, cq: &str, bv: &str) -> Option<(&'static str, Vec<String>)> {
    let mut args = vec!["-vaapi_device".into(), "/dev/dri/renderD128".into()];
    let enc = match codec {
        "h264" => {
            args.extend(["-qp".into(), cq.into()]);
            "h264_vaapi"
        }
        "hevc" => {
            args.extend(["-qp".into(), cq.into()]);
            "hevc_vaapi"
        }
        "vp9" => "vp9_vaapi",
        "av1" => "av1_vaapi",
        _ => return None,
    };
    args.extend(["-b:v".into(), bv.into()]);
    Some((enc, args))
}

fn videotoolbox_encoder(codec: &str, bv: &str) -> Option<(&'static str, Vec<String>)> {
    match codec {
        "h264" => Some(("h264_videotoolbox", vec!["-b:v".into(), bv.into(), "-allow_sw".into(), "1".into()])),
        "hevc" => Some(("hevc_videotoolbox", vec!["-b:v".into(), bv.into(), "-allow_sw".into(), "1".into()])),
        "prores" => Some(("prores_videotoolbox", vec!["-profile:v".into(), "3".into(), "-pix_fmt".into(), "yuv422p10le".into()])),
        _ => None,
    }
}

fn hw_encoder_for(backend: HwAccelBackend, codec: &str, profile: EncodeSpeedProfile, bitrate_kbps: u32) -> Option<(&'static str, Vec<String>)> {
    let bv = format!("{bitrate_kbps}k");
    let cq = profile.crf().to_string();
    match backend {
        HwAccelBackend::Nvenc => nvenc_encoder(codec, profile, &cq, &bv),
        HwAccelBackend::MediaFoundationQsv => qsv_encoder(codec, profile, &cq, &bv),
        HwAccelBackend::Amf => amf_encoder(codec, profile, &bv),
        HwAccelBackend::Vaapi => vaapi_encoder(codec, &cq, &bv),
        HwAccelBackend::VideoToolbox => videotoolbox_encoder(codec, &bv),
        HwAccelBackend::SoftwareSimdFallback => None,
    }
}

fn sw_encoder_for(codec: &str, profile: EncodeSpeedProfile, bitrate_kbps: u32) -> (&'static str, Vec<String>, bool) {
    let bv = format!("{bitrate_kbps}k");
    let crf = profile.crf().to_string();
    match codec {
        "h264" => ("libx264", vec!["-preset".into(), profile.preset_name().into(), "-crf".into(), crf, "-b:v".into(), bv, "-pix_fmt".into(), "yuv420p".into()], false),
        "hevc" => ("libx265", vec!["-preset".into(), profile.preset_name().into(), "-crf".into(), crf, "-b:v".into(), bv, "-pix_fmt".into(), "yuv420p".into()], false),
        "av1" => {
            let p = match profile {
                EncodeSpeedProfile::Speed5x => "10",
                EncodeSpeedProfile::BalancedStudio => "6",
                EncodeSpeedProfile::ArchivalMaster => "3",
            };
            ("libsvtav1", vec!["-preset".into(), p.into(), "-crf".into(), crf, "-b:v".into(), bv], false)
        }
        "vp9" => {
            let cpu = match profile {
                EncodeSpeedProfile::Speed5x => "5",
                EncodeSpeedProfile::BalancedStudio => "2",
                EncodeSpeedProfile::ArchivalMaster => "0",
            };
            ("libvpx-vp9", vec!["-cpu-used".into(), cpu.into(), "-crf".into(), crf, "-b:v".into(), "0".into()], false)
        }
        "prores" => ("prores_ks", vec!["-profile:v".into(), "3".into(), "-pix_fmt".into(), "yuv422p10le".into()], false),
        _ => ("libx264", vec!["-preset".into(), profile.preset_name().into(), "-crf".into(), crf, "-b:v".into(), bv, "-pix_fmt".into(), "yuv420p".into()], true),
    }
}

/// Build a concrete FFmpeg hardware (or software SIMD fallback) encoder dispatch plan.
pub fn build_hw_dispatch_plan(
    caps: &HwDeviceCapabilities,
    codec: &str,
    width: u32,
    height: u32,
    fps: f32,
    profile: EncodeSpeedProfile,
) -> HwEncoderDispatchPlan {
    let codec_norm = normalize_codec(codec);
    let safe_w = width.max(2);
    let safe_h = height.max(2);
    let safe_fps = if fps.is_finite() && fps > 0.0 { fps } else { 30.0 };
    let estimated_bitrate_kbps = profile.estimated_bitrate_kbps(safe_w, safe_h, safe_fps);
    let mut notes = Vec::new();
    let base_args = vec!["-s".into(), format!("{safe_w}x{safe_h}"), "-r".into(), format!("{safe_fps:.3}")];

    let preferred = caps.best_backend();
    if preferred.is_hardware() {
        if let Some((enc, mut args)) = hw_encoder_for(preferred, &codec_norm, profile, estimated_bitrate_kbps) {
            args.extend(base_args);
            notes.push(format!("Selected hardware backend {} ({enc})", preferred.display_name()));
            return HwEncoderDispatchPlan {
                backend: preferred,
                codec: codec_norm,
                ffmpeg_encoder: enc.into(),
                args,
                estimated_bitrate_kbps,
                estimated_speed_multiplier: preferred.estimated_speed_multiplier(),
                fallback_to_software: false,
                notes,
            };
        }
        notes.push(format!(
            "Backend {} does not expose a native encoder for codec `{codec_norm}`; falling back to software",
            preferred.display_name()
        ));
    }

    let (sw_enc, mut sw_args, unknown) = sw_encoder_for(&codec_norm, profile, estimated_bitrate_kbps);
    sw_args.extend(base_args);
    if unknown {
        notes.push(format!("Unknown codec `{codec_norm}`; defaulting to software encoder `{sw_enc}`"));
    } else if preferred == HwAccelBackend::SoftwareSimdFallback {
        notes.push(format!("Using software SIMD fallback encoder `{sw_enc}`"));
    }

    HwEncoderDispatchPlan {
        backend: HwAccelBackend::SoftwareSimdFallback,
        codec: codec_norm,
        ffmpeg_encoder: sw_enc.into(),
        args: sw_args,
        estimated_bitrate_kbps,
        estimated_speed_multiplier: HwAccelBackend::SoftwareSimdFallback.estimated_speed_multiplier(),
        fallback_to_software: true,
        notes,
    }
}

/// Safely probe FFmpeg on `PATH` for hardware video encoder names (`_nvenc`, `_qsv`, `_amf`,
/// `_vaapi`, `_videotoolbox`). Returns an empty list if FFmpeg is missing or exits non-zero.
pub fn probe_ffmpeg_hw_encoders() -> Vec<String> {
    let output = match std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-encoders"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .output()
    {
        Ok(out) if out.status.success() => out,
        _ => return Vec::new(),
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut found = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let _flags = parts.next();
        let Some(name) = parts.next() else { continue };
        let is_hw = name.ends_with("_nvenc")
            || name.ends_with("_qsv")
            || name.ends_with("_amf")
            || name.ends_with("_vaapi")
            || name.ends_with("_videotoolbox");
        if is_hw && !found.iter().any(|existing| existing == name) {
            found.push(name.to_string());
        }
    }
    found.sort();
    found
}

impl HwDeviceCapabilities {
    /// Safely probe hardware encoder availability using OS metadata, driver library presence,
    /// and optional environment overrides (`COCUT_FORCE_SW_ENCODE=1`, `COCUT_HW_BACKEND=...`).
    pub fn probe() -> Self {
        let logical_cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
        let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        let mut notes = Vec::new();

        if std::env::var_os("COCUT_FORCE_SW_ENCODE").is_some_and(|v| v == "1" || v == "true") {
            notes.push("COCUT_FORCE_SW_ENCODE enabled; forcing software SIMD fallback".into());
            return Self {
                available_backends: vec![HwAccelBackend::SoftwareSimdFallback],
                recommended: HwAccelBackend::SoftwareSimdFallback,
                logical_cpus,
                platform,
                notes,
            };
        }

        let mut backends = detect_platform_backends(&mut notes);
        if let Some(forced) = env_override_backend() {
            if !backends.contains(&forced) {
                backends.insert(0, forced);
            }
            notes.push(format!("COCUT_HW_BACKEND override selected {}", forced.display_name()));
            if !backends.contains(&HwAccelBackend::SoftwareSimdFallback) {
                backends.push(HwAccelBackend::SoftwareSimdFallback);
            }
            return Self {
                available_backends: backends,
                recommended: forced,
                logical_cpus,
                platform,
                notes,
            };
        }

        if !backends.contains(&HwAccelBackend::SoftwareSimdFallback) {
            backends.push(HwAccelBackend::SoftwareSimdFallback);
        }
        let recommended = backends.first().copied().unwrap_or(HwAccelBackend::SoftwareSimdFallback);
        Self { available_backends: backends, recommended, logical_cpus, platform, notes }
    }

    /// Return the highest-priority detected backend.
    pub fn best_backend(&self) -> HwAccelBackend {
        self.recommended
    }

    /// Check whether `backend` is present in the probed capabilities list.
    pub fn supports(&self, backend: HwAccelBackend) -> bool {
        self.available_backends.contains(&backend)
    }
}

fn env_override_backend() -> Option<HwAccelBackend> {
    let val = std::env::var("COCUT_HW_BACKEND").ok()?;
    match val.trim().to_ascii_lowercase().as_str() {
        "qsv" | "mf" | "mediafoundation" => Some(HwAccelBackend::MediaFoundationQsv),
        "nvenc" | "nvidia" => Some(HwAccelBackend::Nvenc),
        "amf" | "amd" => Some(HwAccelBackend::Amf),
        "videotoolbox" | "vt" => Some(HwAccelBackend::VideoToolbox),
        "vaapi" => Some(HwAccelBackend::Vaapi),
        "sw" | "software" | "simd" => Some(HwAccelBackend::SoftwareSimdFallback),
        _ => None,
    }
}

fn detect_platform_backends(notes: &mut Vec<String>) -> Vec<HwAccelBackend> {
    let mut found = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if any_path_exists(&[r"C:\Windows\System32\nvEncodeAPI64.dll", r"C:\Windows\System32\nvcuda.dll"]) {
            found.push(HwAccelBackend::Nvenc);
            notes.push("Detected NVIDIA NVENC runtime DLL".into());
        }
        if any_path_exists(&[r"C:\Windows\System32\amfrt64.dll"]) {
            found.push(HwAccelBackend::Amf);
            notes.push("Detected AMD AMF runtime DLL".into());
        }
        if any_path_exists(&[r"C:\Windows\System32\mfplat.dll"]) {
            found.push(HwAccelBackend::MediaFoundationQsv);
            notes.push("Detected Windows MediaFoundation runtime".into());
        }
    }
    #[cfg(target_os = "macos")]
    {
        if Path::new("/System/Library/Frameworks/VideoToolbox.framework").exists() {
            found.push(HwAccelBackend::VideoToolbox);
            notes.push("Detected Apple VideoToolbox framework".into());
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if Path::new("/dev/dri/renderD128").exists() {
            found.push(HwAccelBackend::Vaapi);
            notes.push("Detected DRM render node /dev/dri/renderD128 for VA-API".into());
        }
        if any_path_exists(&["/usr/lib/x86_64-linux-gnu/libnvidia-encode.so.1", "/usr/lib64/libnvidia-encode.so.1"]) {
            found.insert(0, HwAccelBackend::Nvenc);
            notes.push("Detected libnvidia-encode.so.1 for NVENC".into());
        }
    }
    found
}

#[cfg(any(target_os = "windows", all(unix, not(target_os = "macos"))))]
fn any_path_exists(paths: &[&str]) -> bool {
    paths.iter().any(|p| Path::new(p).exists())
}

/// Quality vs. throughput profile for export encoding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EncodeSpeedProfile {
    /// Targets ~5x realtime throughput for rapid drafts and social cuts.
    Speed5x,
    /// Balanced studio quality and speed for standard 1080p/4K deliverables.
    #[default]
    BalancedStudio,
    /// Highest fidelity archival master (slower, two-pass capable).
    ArchivalMaster,
}

impl EncodeSpeedProfile {
    /// Display label for export presets.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Speed5x => "5x Speed Draft",
            Self::BalancedStudio => "Balanced Studio",
            Self::ArchivalMaster => "Archival Master",
        }
    }

    /// Relative encoding speed target vs. `BalancedStudio = 1.0`.
    pub const fn target_speed_factor(self) -> f32 {
        match self {
            Self::Speed5x => 5.0,
            Self::BalancedStudio => 1.0,
            Self::ArchivalMaster => 0.35,
        }
    }

    /// Recommended CRF value for quality-driven encoding.
    pub const fn crf(self) -> u8 {
        match self {
            Self::Speed5x => 24,
            Self::BalancedStudio => 19,
            Self::ArchivalMaster => 14,
        }
    }

    /// Recommended encoder speed preset name.
    pub const fn preset_name(self) -> &'static str {
        match self {
            Self::Speed5x => "ultrafast",
            Self::BalancedStudio => "medium",
            Self::ArchivalMaster => "veryslow",
        }
    }

    /// Whether B-frames should be enabled.
    pub const fn use_b_frames(self) -> bool {
        !matches!(self, Self::Speed5x)
    }

    /// Whether two-pass bitrate control is recommended.
    pub const fn two_pass(self) -> bool {
        matches!(self, Self::ArchivalMaster)
    }

    /// Heuristic video bitrate target in kbps for the given dimensions and frame rate.
    pub fn estimated_bitrate_kbps(self, width: u32, height: u32, fps: f32) -> u32 {
        let pixels = (width as f64) * (height as f64);
        let base_1080p30 = match self {
            Self::Speed5x => 8_000.0,
            Self::BalancedStudio => 14_000.0,
            Self::ArchivalMaster => 32_000.0,
        };
        let scale = (pixels / (1920.0 * 1080.0)) * ((fps.max(1.0) as f64) / 30.0).sqrt();
        (base_1080p30 * scale).clamp(1_000.0, 250_000.0).round() as u32
    }
}

/// Output format/shape for one job inside a [`MultiDeliverablePlan`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DeliverableKind {
    LandscapeVideo { width: u32, height: u32, fps: u32 },
    VerticalVideo { width: u32, height: u32, fps: u32 },
    ThumbnailPng { width: u32, height: u32 },
    MasterAudio { sample_rate: u32, channels: u16, format: String },
}

/// Single output job within a simultaneous multi-deliverable export plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliverableJob {
    pub id: String,
    pub label: String,
    pub kind: DeliverableKind,
    pub output_path: PathBuf,
    pub profile: EncodeSpeedProfile,
    pub backend: HwAccelBackend,
    pub enabled: bool,
}

/// Coordinates simultaneous export of 16:9 4K/1080p, 9:16 vertical, thumbnail PNG, and master audio.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultiDeliverablePlan {
    pub jobs: Vec<DeliverableJob>,
}

impl MultiDeliverablePlan {
    /// Create an empty plan.
    pub fn new() -> Self {
        Self { jobs: Vec::new() }
    }

    /// Standard Creator Pack plan: 16:9 4K, 16:9 1080p, 9:16 Vertical, Thumbnail PNG, and Master Audio.
    pub fn creator_pack(base_dir: &Path, stem: &str, profile: EncodeSpeedProfile, backend: HwAccelBackend) -> Self {
        let jobs = vec![
            DeliverableJob {
                id: "landscape_4k".into(),
                label: "16:9 4K Master".into(),
                kind: DeliverableKind::LandscapeVideo { width: 3840, height: 2160, fps: 30 },
                output_path: base_dir.join(format!("{stem}_4k_16x9.mp4")),
                profile,
                backend,
                enabled: true,
            },
            DeliverableJob {
                id: "landscape_1080p".into(),
                label: "16:9 1080p Web".into(),
                kind: DeliverableKind::LandscapeVideo { width: 1920, height: 1080, fps: 30 },
                output_path: base_dir.join(format!("{stem}_1080p_16x9.mp4")),
                profile,
                backend,
                enabled: true,
            },
            DeliverableJob {
                id: "vertical_9x16".into(),
                label: "9:16 Vertical Reel".into(),
                kind: DeliverableKind::VerticalVideo { width: 1080, height: 1920, fps: 30 },
                output_path: base_dir.join(format!("{stem}_vertical_9x16.mp4")),
                profile,
                backend,
                enabled: true,
            },
            DeliverableJob {
                id: "thumbnail_png".into(),
                label: "Thumbnail PNG".into(),
                kind: DeliverableKind::ThumbnailPng { width: 1280, height: 720 },
                output_path: base_dir.join(format!("{stem}_thumbnail.png")),
                profile,
                backend: HwAccelBackend::SoftwareSimdFallback,
                enabled: true,
            },
            DeliverableJob {
                id: "master_audio".into(),
                label: "Master Audio WAV".into(),
                kind: DeliverableKind::MasterAudio { sample_rate: 48_000, channels: 2, format: "wav".into() },
                output_path: base_dir.join(format!("{stem}_master.wav")),
                profile,
                backend: HwAccelBackend::SoftwareSimdFallback,
                enabled: true,
            },
        ];
        Self { jobs }
    }

    /// Append a deliverable job to the plan.
    pub fn add_job(&mut self, job: DeliverableJob) {
        self.jobs.push(job);
    }

    /// All configured jobs.
    pub fn jobs(&self) -> &[DeliverableJob] {
        &self.jobs
    }

    /// Iterator over enabled jobs only.
    pub fn enabled_jobs(&self) -> impl Iterator<Item = &DeliverableJob> {
        self.jobs.iter().filter(|j| j.enabled)
    }

    /// Total number of jobs in the plan.
    pub fn job_count(&self) -> usize {
        self.jobs.len()
    }

    /// Rough wall-clock estimate (in seconds) to encode all enabled jobs for `duration_secs`.
    pub fn estimate_total_encode_seconds(&self, duration_secs: f64) -> f64 {
        let dur = duration_secs.max(0.0);
        let mut total = 0.0;
        for job in self.enabled_jobs() {
            total += estimate_job_seconds(job, dur);
        }
        total
    }

    /// Validate that job ids are non-empty, unique, and have valid dimensions / audio rates.
    pub fn validate(&self) -> Result<(), String> {
        let mut seen = std::collections::BTreeSet::new();
        for job in &self.jobs {
            if job.id.trim().is_empty() {
                return Err("deliverable job id must not be empty".into());
            }
            if !seen.insert(job.id.as_str()) {
                return Err(format!("duplicate deliverable job id `{}`", job.id));
            }
            validate_deliverable_kind(&job.id, &job.kind)?;
        }
        Ok(())
    }
}

fn estimate_job_seconds(job: &DeliverableJob, dur: f64) -> f64 {
    match &job.kind {
        DeliverableKind::LandscapeVideo { width, height, fps }
        | DeliverableKind::VerticalVideo { width, height, fps } => {
            let res_factor = ((*width as f64) * (*height as f64)) / (1920.0 * 1080.0);
            let fps_factor = (*fps as f64) / 30.0;
            let hw = job.backend.estimated_speed_multiplier() as f64;
            let prof = job.profile.target_speed_factor() as f64;
            (dur * res_factor * fps_factor) / (hw * prof).max(0.1)
        }
        DeliverableKind::ThumbnailPng { .. } => 0.25,
        DeliverableKind::MasterAudio { .. } => dur * 0.05,
    }
}

fn validate_deliverable_kind(id: &str, kind: &DeliverableKind) -> Result<(), String> {
    match kind {
        DeliverableKind::LandscapeVideo { width, height, fps }
        | DeliverableKind::VerticalVideo { width, height, fps } => {
            if *width == 0 || *height == 0 || *fps == 0 {
                return Err(format!("job `{id}` has zero video dimension or fps"));
            }
        }
        DeliverableKind::ThumbnailPng { width, height } => {
            if *width == 0 || *height == 0 {
                return Err(format!("job `{id}` has zero thumbnail dimension"));
            }
        }
        DeliverableKind::MasterAudio { sample_rate, channels, format } => {
            if *sample_rate == 0 || *channels == 0 || format.trim().is_empty() {
                return Err(format!("job `{id}` has invalid audio settings"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::hw_accel::{
        DeliverableKind, EncodeSpeedProfile, HwAccelBackend, HwDeviceCapabilities,
        MultiDeliverablePlan, build_hw_dispatch_plan, probe_ffmpeg_hw_encoders,
    };

    fn caps_with(backend: HwAccelBackend) -> HwDeviceCapabilities {
        let mut available_backends = vec![backend];
        if backend != HwAccelBackend::SoftwareSimdFallback {
            available_backends.push(HwAccelBackend::SoftwareSimdFallback);
        }
        HwDeviceCapabilities {
            available_backends,
            recommended: backend,
            logical_cpus: 8,
            platform: "test-x86_64".into(),
            notes: Vec::new(),
        }
    }

    #[test]
    fn hw_dispatch_plan_maps_all_backends_and_codecs() {
        let cases = [
            (HwAccelBackend::Nvenc, "h264", "h264_nvenc", false),
            (HwAccelBackend::Nvenc, "hevc", "hevc_nvenc", false),
            (HwAccelBackend::Nvenc, "av1", "av1_nvenc", false),
            (HwAccelBackend::MediaFoundationQsv, "h264", "h264_qsv", false),
            (HwAccelBackend::Amf, "h264", "h264_amf", false),
            (HwAccelBackend::Vaapi, "h264", "h264_vaapi", false),
            (HwAccelBackend::VideoToolbox, "h264", "h264_videotoolbox", false),
            (HwAccelBackend::SoftwareSimdFallback, "h264", "libx264", true),
        ];
        for (backend, codec, expected_enc, expected_fallback) in cases {
            let plan = build_hw_dispatch_plan(
                &caps_with(backend),
                codec,
                1920,
                1080,
                30.0,
                EncodeSpeedProfile::BalancedStudio,
            );
            assert_eq!(plan.ffmpeg_encoder, expected_enc, "backend={backend:?} codec={codec}");
            assert_eq!(plan.fallback_to_software, expected_fallback);
            assert!(plan.estimated_bitrate_kbps > 0);
            assert!(!plan.args.is_empty());
        }
    }

    #[test]
    fn hw_dispatch_plan_falls_back_for_unsupported_or_unknown_codec() {
        let unsupported = build_hw_dispatch_plan(
            &caps_with(HwAccelBackend::Nvenc),
            "prores",
            1920,
            1080,
            24.0,
            EncodeSpeedProfile::ArchivalMaster,
        );
        assert!(unsupported.fallback_to_software);
        assert_eq!(unsupported.ffmpeg_encoder, "prores_ks");
        assert_eq!(unsupported.backend, HwAccelBackend::SoftwareSimdFallback);

        let unknown = build_hw_dispatch_plan(
            &caps_with(HwAccelBackend::Vaapi),
            "mystery_codec",
            1280,
            720,
            60.0,
            EncodeSpeedProfile::Speed5x,
        );
        assert!(unknown.fallback_to_software);
        assert_eq!(unknown.ffmpeg_encoder, "libx264");
        assert!(unknown.notes.iter().any(|n| n.contains("Unknown codec")));
    }

    #[test]
    fn probe_ffmpeg_hw_encoders_never_panics() {
        let encoders = probe_ffmpeg_hw_encoders();
        assert!(encoders.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn hw_capabilities_probe_is_safe_and_always_includes_software_fallback() {
        let caps = HwDeviceCapabilities::probe();
        assert!(caps.logical_cpus >= 1);
        assert!(caps.supports(HwAccelBackend::SoftwareSimdFallback));
        assert!(caps.supports(caps.best_backend()));
        assert!(!HwAccelBackend::SoftwareSimdFallback.is_hardware());
        assert!(HwAccelBackend::Nvenc.is_hardware());
        assert!(HwAccelBackend::MediaFoundationQsv.is_hardware());
    }

    #[test]
    fn encode_profiles_scale_bitrate_and_speed_targets() {
        let fast = EncodeSpeedProfile::Speed5x.estimated_bitrate_kbps(1920, 1080, 30.0);
        let bal = EncodeSpeedProfile::BalancedStudio.estimated_bitrate_kbps(1920, 1080, 30.0);
        let arch = EncodeSpeedProfile::ArchivalMaster.estimated_bitrate_kbps(1920, 1080, 30.0);
        assert!(fast < bal && bal < arch);
        assert!(!EncodeSpeedProfile::Speed5x.use_b_frames());
        assert!(EncodeSpeedProfile::ArchivalMaster.two_pass());
        assert_eq!(EncodeSpeedProfile::Speed5x.target_speed_factor(), 5.0);
    }

    #[test]
    fn multi_deliverable_creator_pack_validates_and_includes_all_outputs() {
        let plan = MultiDeliverablePlan::creator_pack(
            Path::new("out"),
            "episode01",
            EncodeSpeedProfile::BalancedStudio,
            HwAccelBackend::MediaFoundationQsv,
        );
        assert_eq!(plan.job_count(), 5);
        assert!(plan.validate().is_ok());
        assert!(plan.jobs().iter().any(|j| matches!(j.kind, DeliverableKind::LandscapeVideo { width: 3840, height: 2160, .. })));
        assert!(plan.jobs().iter().any(|j| matches!(j.kind, DeliverableKind::LandscapeVideo { width: 1920, height: 1080, .. })));
        assert!(plan.jobs().iter().any(|j| matches!(j.kind, DeliverableKind::VerticalVideo { width: 1080, height: 1920, .. })));
        assert!(plan.jobs().iter().any(|j| matches!(j.kind, DeliverableKind::ThumbnailPng { .. })));
        assert!(plan.jobs().iter().any(|j| matches!(j.kind, DeliverableKind::MasterAudio { .. })));

        let hw_est = plan.estimate_total_encode_seconds(120.0);
        let sw_plan = MultiDeliverablePlan::creator_pack(
            Path::new("out"),
            "episode01",
            EncodeSpeedProfile::BalancedStudio,
            HwAccelBackend::SoftwareSimdFallback,
        );
        let sw_est = sw_plan.estimate_total_encode_seconds(120.0);
        assert!(hw_est > 0.0 && hw_est < sw_est);
    }
}
