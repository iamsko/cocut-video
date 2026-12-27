//! # cocut-automation
//!
//! The CoCut MCP server (official `rmcp` SDK, stdio transport).
//!
//! * **Headless** mode drives an in-process [`cocut_engine::Session`]: every engine command,
//!   project/sequence inspection and frame rendering (PNG) — no window needed.
//! * **Live** mode ([`live`], plain `mcp`) sends each call to the open desktop app while agents may
//!   use it (Settings ▸ AI Integrations; with the suite's `AI-MCP` flag the CoCut Launcher's
//!   switch). While they may but it is closed, the closed-app choice (`--when-closed`) opens it,
//!   works headless or answers an error; while they may not, calls go to a headless session and the
//!   window-only tools say how to turn agents on. In the window agents can also inspect, screenshot, click, drag, scroll and type in
//!   the live UI — every menu, panel, timeline gesture and keystroke.
//! * **Bridge** mode (`--bridge`, deprecated) forwards to an app started with
//!   `cocut --control <port>` over the JSON-lines control channel.

#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable))]

pub mod bridge;
pub mod http_transport;
pub mod live;
pub mod long_job;
pub mod mcp_v2;
pub mod mcp_v3;
pub mod mcp_v4;
pub mod mcp_v5;
pub mod server;
pub mod studio_catalog;

pub use bridge::BridgeClient;
pub use server::CoCutMcp;

#[derive(Debug, thiserror::Error)]
pub enum AutomationError {
    #[error("{0}")]
    BadRequest(String),
    #[error(transparent)]
    Engine(#[from] cocut_engine::EngineError),
    #[error("bridge: {0}")]
    Bridge(String),
    #[error("app: {0}")]
    App(String),
    #[error("{0}")]
    Other(String),
}

/// Encode RGBA8 as PNG, downscaled so the longest side is at most `max_side` (0 = no limit).
pub fn png_rgba(w: u32, h: u32, rgba: Vec<u8>, max_side: u32) -> Result<Vec<u8>, AutomationError> {
    let mut img = image::RgbaImage::from_raw(w, h, rgba).ok_or_else(|| AutomationError::Other("bad image".into()))?;
    if max_side > 0 && w.max(h) > max_side {
        let s = max_side as f32 / w.max(h) as f32;
        img = image::imageops::resize(&img, ((w as f32 * s) as u32).max(1), ((h as f32 * s) as u32).max(1), image::imageops::FilterType::Triangle);
    }
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).map_err(|e| AutomationError::Other(e.to_string()))?;
    Ok(out.into_inner())
}

/// Encode RGBA8 as JPEG (flattened over dark obsidian `#0B0D12`), downscaled so the longest side is at most `max_side` (0 = no limit).
pub fn jpeg_rgba(w: u32, h: u32, rgba: Vec<u8>, max_side: u32, quality: u8) -> Result<Vec<u8>, AutomationError> {
    let mut img = image::RgbaImage::from_raw(w, h, rgba).ok_or_else(|| AutomationError::Other("bad image".into()))?;
    if max_side > 0 && w.max(h) > max_side {
        let s = max_side as f32 / w.max(h) as f32;
        img = image::imageops::resize(&img, ((w as f32 * s) as u32).max(1), ((h as f32 * s) as u32).max(1), image::imageops::FilterType::Triangle);
    }
    let (rw, rh) = img.dimensions();
    let mut rgb = image::RgbImage::new(rw, rh);
    for (x, y, px) in img.enumerate_pixels() {
        let a = px[3] as f32 / 255.0;
        let inv = 1.0 - a;
        let r = (px[0] as f32 * a + 11.0 * inv).round().clamp(0.0, 255.0) as u8;
        let g = (px[1] as f32 * a + 13.0 * inv).round().clamp(0.0, 255.0) as u8;
        let b = (px[2] as f32 * a + 18.0 * inv).round().clamp(0.0, 255.0) as u8;
        rgb.put_pixel(x, y, image::Rgb([r, g, b]));
    }
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.clamp(10, 100));
    enc.encode_image(&rgb).map_err(|e| AutomationError::Other(e.to_string()))?;
    Ok(out)
}
