//! Native multi-format re-director (`#21`: `1 Master -> 12 Real Layouts`).
//!
//! Computes guaranteed in-bounds, non-zero-area, safe-margin-aware scene
//! layouts across 12 distinct deliverable formats including vertical social,
//! editorial carousels, cinema scope, and 3 CTR thumbnail compositions.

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

use serde::{Deserialize, Serialize};

/// Canonical 12 output deliverable layouts generated from a single master scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliverableLayoutKind {
    Master16x9_4K,
    Hd16x9_1080p,
    Shorts9x16,
    TikTokSafe9x16,
    Reels9x16,
    FeedPortrait4x5,
    Square1x1,
    CinemaScope21x9,
    EditorialCarousel3x4,
    CtrThumbnailBoldA,
    CtrThumbnailSplitB,
    CtrThumbnailCloseUpC,
}

impl DeliverableLayoutKind {
    /// Complete ordered list of all 12 supported deliverable layouts.
    pub const ALL_12: [Self; 12] = [
        Self::Master16x9_4K,
        Self::Hd16x9_1080p,
        Self::Shorts9x16,
        Self::TikTokSafe9x16,
        Self::Reels9x16,
        Self::FeedPortrait4x5,
        Self::Square1x1,
        Self::CinemaScope21x9,
        Self::EditorialCarousel3x4,
        Self::CtrThumbnailBoldA,
        Self::CtrThumbnailSplitB,
        Self::CtrThumbnailCloseUpC,
    ];

    /// Target output pixel resolution `(width, height)`.
    pub const fn dimensions(self) -> (u32, u32) {
        match self {
            Self::Master16x9_4K => (3840, 2160),
            Self::Hd16x9_1080p => (1920, 1080),
            Self::Shorts9x16 | Self::TikTokSafe9x16 | Self::Reels9x16 => (1080, 1920),
            Self::FeedPortrait4x5 => (1080, 1350),
            Self::Square1x1 => (1080, 1080),
            Self::CinemaScope21x9 => (2560, 1080),
            Self::EditorialCarousel3x4 => (1080, 1440),
            Self::CtrThumbnailBoldA | Self::CtrThumbnailSplitB | Self::CtrThumbnailCloseUpC => {
                (1280, 720)
            }
        }
    }

    /// Machine-readable slug identifier.
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Master16x9_4K => "master_16x9_4k",
            Self::Hd16x9_1080p => "hd_16x9_1080p",
            Self::Shorts9x16 => "shorts_9x16",
            Self::TikTokSafe9x16 => "tiktok_safe_9x16",
            Self::Reels9x16 => "reels_9x16",
            Self::FeedPortrait4x5 => "feed_portrait_4x5",
            Self::Square1x1 => "square_1x1",
            Self::CinemaScope21x9 => "cinemascope_21x9",
            Self::EditorialCarousel3x4 => "editorial_carousel_3x4",
            Self::CtrThumbnailBoldA => "ctr_thumbnail_bold_a",
            Self::CtrThumbnailSplitB => "ctr_thumbnail_split_b",
            Self::CtrThumbnailCloseUpC => "ctr_thumbnail_close_up_c",
        }
    }

    /// Human-readable display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Master16x9_4K => "Master 16:9 4K",
            Self::Hd16x9_1080p => "HD 16:9 1080p",
            Self::Shorts9x16 => "Shorts 9:16",
            Self::TikTokSafe9x16 => "TikTok Safe 9:16",
            Self::Reels9x16 => "Reels 9:16",
            Self::FeedPortrait4x5 => "Feed Portrait 4:5",
            Self::Square1x1 => "Square 1:1",
            Self::CinemaScope21x9 => "CinemaScope 21:9",
            Self::EditorialCarousel3x4 => "Editorial Carousel 3:4",
            Self::CtrThumbnailBoldA => "CTR Thumbnail Bold A",
            Self::CtrThumbnailSplitB => "CTR Thumbnail Split B",
            Self::CtrThumbnailCloseUpC => "CTR Thumbnail Close-Up C",
        }
    }

    /// Normalized safe margin insets `(left, top, right, bottom)`.
    pub const fn safe_margins_norm(self) -> [f32; 4] {
        match self {
            Self::TikTokSafe9x16 => [0.06, 0.11, 0.15, 0.22],
            Self::Shorts9x16 => [0.05, 0.09, 0.12, 0.18],
            Self::Reels9x16 => [0.05, 0.08, 0.10, 0.17],
            Self::FeedPortrait4x5 | Self::EditorialCarousel3x4 => [0.06, 0.06, 0.06, 0.08],
            Self::Square1x1 => [0.06, 0.06, 0.06, 0.06],
            Self::CinemaScope21x9 => [0.05, 0.07, 0.05, 0.07],
            Self::CtrThumbnailBoldA | Self::CtrThumbnailSplitB | Self::CtrThumbnailCloseUpC => {
                [0.04, 0.05, 0.04, 0.05]
            }
            Self::Master16x9_4K | Self::Hd16x9_1080p => [0.04, 0.05, 0.04, 0.06],
        }
    }
}

/// Semantic role of a visual element inside a [`MasterSceneSpec`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElementRole {
    #[default]
    HeroSubject,
    Headline,
    Subtitle,
    LogoBadge,
    CtaBanner,
    Callout,
    BackgroundCard,
}

/// Normalized scene element authored once in the master composition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MasterSceneElement {
    pub id: String,
    pub role: ElementRole,
    pub norm_x: f32,
    pub norm_y: f32,
    pub norm_w: f32,
    pub norm_h: f32,
    pub priority: u8,
    pub allow_reflow: bool,
}

/// Source master composition specification.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MasterSceneSpec {
    pub title: String,
    pub master_width: u32,
    pub master_height: u32,
    pub focal_x: f32,
    pub focal_y: f32,
    pub elements: Vec<MasterSceneElement>,
}

impl Default for MasterSceneSpec {
    fn default() -> Self {
        Self {
            title: "Master Scene".into(),
            master_width: 3840,
            master_height: 2160,
            focal_x: 0.5,
            focal_y: 0.45,
            elements: vec![
                MasterSceneElement {
                    id: "hero".into(),
                    role: ElementRole::HeroSubject,
                    norm_x: 0.28,
                    norm_y: 0.14,
                    norm_w: 0.44,
                    norm_h: 0.68,
                    priority: 10,
                    allow_reflow: true,
                },
                MasterSceneElement {
                    id: "headline".into(),
                    role: ElementRole::Headline,
                    norm_x: 0.08,
                    norm_y: 0.10,
                    norm_w: 0.84,
                    norm_h: 0.14,
                    priority: 9,
                    allow_reflow: true,
                },
                MasterSceneElement {
                    id: "subtitle".into(),
                    role: ElementRole::Subtitle,
                    norm_x: 0.10,
                    norm_y: 0.78,
                    norm_w: 0.80,
                    norm_h: 0.10,
                    priority: 8,
                    allow_reflow: true,
                },
            ],
        }
    }
}

/// Pixel-exact redirected bounding box for a single element inside a target layout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RedirectedElementRect {
    pub id: String,
    pub role: ElementRole,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub font_scale: f32,
}

/// Full redirected layout plan for one [`DeliverableLayoutKind`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RedirectedLayoutPlan {
    pub kind: DeliverableLayoutKind,
    pub width: u32,
    pub height: u32,
    /// Normalized `[x, y, w, h]` focal crop window sampled from the master frame.
    pub crop_region_norm: [f32; 4],
    /// Pixel safe zone `[left, top, right, bottom]`.
    pub safe_area_px: [u32; 4],
    pub elements: Vec<RedirectedElementRect>,
    pub all_in_bounds: bool,
}

/// Pure-Rust re-director mapping one [`MasterSceneSpec`] onto all 12 deliverables.
#[derive(Clone, Copy, Debug, Default)]
pub struct MultiFormatRedirector;

impl MultiFormatRedirector {
    /// Generate all 12 validated deliverable layout plans from `spec`.
    pub fn redirect_all_12(spec: &MasterSceneSpec) -> Vec<RedirectedLayoutPlan> {
        let mut plans = Vec::with_capacity(DeliverableLayoutKind::ALL_12.len());
        for kind in DeliverableLayoutKind::ALL_12 {
            plans.push(redirect_one(spec, kind));
        }
        plans
    }
}

fn redirect_one(spec: &MasterSceneSpec, kind: DeliverableLayoutKind) -> RedirectedLayoutPlan {
    let (dst_w, dst_h) = kind.dimensions();
    let src_aspect = (spec.master_width.max(1) as f32) / (spec.master_height.max(1) as f32);
    let dst_aspect = (dst_w.max(1) as f32) / (dst_h.max(1) as f32);
    let focal_x = sanitize_unit(spec.focal_x, 0.5);
    let focal_y = sanitize_unit(spec.focal_y, 0.45);
    let crop = compute_crop_region(src_aspect, dst_aspect, focal_x, focal_y, kind);

    let [ml, mt, mr, mb] = kind.safe_margins_norm();
    let safe_l = ((dst_w as f32) * ml).round() as u32;
    let safe_t = ((dst_h as f32) * mt).round() as u32;
    let safe_r = dst_w.saturating_sub(((dst_w as f32) * mr).round() as u32).max(safe_l + 1);
    let safe_b = dst_h.saturating_sub(((dst_h as f32) * mb).round() as u32).max(safe_t + 1);
    let safe_box = [safe_l, safe_t, safe_r, safe_b];

    let mut elements = Vec::with_capacity(spec.elements.len());
    for elem in &spec.elements {
        elements.push(project_element(elem, crop, safe_box, (dst_w, dst_h), kind));
    }

    let all_in_bounds = elements.iter().all(|r| {
        r.width >= 1
            && r.height >= 1
            && r.x.saturating_add(r.width) <= dst_w
            && r.y.saturating_add(r.height) <= dst_h
    });

    RedirectedLayoutPlan {
        kind,
        width: dst_w,
        height: dst_h,
        crop_region_norm: crop,
        safe_area_px: safe_box,
        elements,
        all_in_bounds,
    }
}

fn compute_crop_region(
    src_aspect: f32,
    dst_aspect: f32,
    focal_x: f32,
    focal_y: f32,
    kind: DeliverableLayoutKind,
) -> [f32; 4] {
    let zoom = match kind {
        DeliverableLayoutKind::CtrThumbnailCloseUpC => 0.72,
        DeliverableLayoutKind::CtrThumbnailBoldA => 0.88,
        _ => 1.0,
    };
    let (mut cw, mut ch) = if src_aspect > dst_aspect {
        (dst_aspect / src_aspect, 1.0)
    } else {
        (1.0, src_aspect / dst_aspect)
    };
    cw = (cw * zoom).clamp(0.15, 1.0);
    ch = (ch * zoom).clamp(0.15, 1.0);
    let cx = (focal_x - cw * 0.5).clamp(0.0, 1.0 - cw);
    let cy = (focal_y - ch * 0.5).clamp(0.0, 1.0 - ch);
    [cx, cy, cw, ch]
}

fn project_element(
    elem: &MasterSceneElement,
    crop: [f32; 4],
    safe: [u32; 4],
    canvas: (u32, u32),
    kind: DeliverableLayoutKind,
) -> RedirectedElementRect {
    let (dst_w, dst_h) = canvas;
    let [safe_l, safe_t, safe_r, safe_b] = safe;
    let safe_w = safe_r.saturating_sub(safe_l).max(1);
    let safe_h = safe_b.saturating_sub(safe_t).max(1);

    let ex = sanitize_unit(elem.norm_x, 0.1);
    let ey = sanitize_unit(elem.norm_y, 0.1);
    let ew = sanitize_positive(elem.norm_w, 0.3, 1.0);
    let eh = sanitize_positive(elem.norm_h, 0.15, 1.0);

    let (bound_l, bound_t, bound_w, bound_h) = if elem.role == ElementRole::BackgroundCard {
        (0, 0, dst_w.max(1), dst_h.max(1))
    } else {
        (safe_l, safe_t, safe_w, safe_h)
    };

    let (nx, ny, nw, nh) = if elem.allow_reflow {
        reflow_norm_for_kind(elem.role, (ex, ey, ew, eh), crop, kind)
    } else {
        (
            (ex - crop[0]) / crop[2].max(0.01),
            (ey - crop[1]) / crop[3].max(0.01),
            ew / crop[2].max(0.01),
            eh / crop[3].max(0.01),
        )
    };

    let w_px = ((nw.clamp(0.05, 1.0)) * (bound_w as f32))
        .round()
        .clamp(1.0, bound_w as f32) as u32;
    let h_px = ((nh.clamp(0.05, 1.0)) * (bound_h as f32))
        .round()
        .clamp(1.0, bound_h as f32) as u32;
    let max_x = bound_l.saturating_add(bound_w.saturating_sub(w_px));
    let max_y = bound_t.saturating_add(bound_h.saturating_sub(h_px));
    let raw_x = (bound_l as f32) + nx.clamp(0.0, 1.0) * ((bound_w.saturating_sub(w_px)) as f32);
    let raw_y = (bound_t as f32) + ny.clamp(0.0, 1.0) * ((bound_h.saturating_sub(h_px)) as f32);
    let x_px = (raw_x.round().max(bound_l as f32) as u32).clamp(bound_l, max_x.max(bound_l));
    let y_px = (raw_y.round().max(bound_t as f32) as u32).clamp(bound_t, max_y.max(bound_t));

    let font_scale = match kind {
        DeliverableLayoutKind::CtrThumbnailBoldA | DeliverableLayoutKind::CtrThumbnailCloseUpC => 1.35,
        DeliverableLayoutKind::CtrThumbnailSplitB => 1.2,
        DeliverableLayoutKind::Shorts9x16
        | DeliverableLayoutKind::TikTokSafe9x16
        | DeliverableLayoutKind::Reels9x16 => 1.15,
        DeliverableLayoutKind::Master16x9_4K => 2.0,
        _ => 1.0,
    };

    RedirectedElementRect {
        id: elem.id.clone(),
        role: elem.role,
        x: x_px.min(dst_w.saturating_sub(1)),
        y: y_px.min(dst_h.saturating_sub(1)),
        width: w_px.min(dst_w.saturating_sub(x_px.min(dst_w.saturating_sub(1))).max(1)),
        height: h_px.min(dst_h.saturating_sub(y_px.min(dst_h.saturating_sub(1))).max(1)),
        font_scale,
    }
}

fn reflow_norm_for_kind(
    role: ElementRole,
    src: (f32, f32, f32, f32),
    crop: [f32; 4],
    kind: DeliverableLayoutKind,
) -> (f32, f32, f32, f32) {
    match (kind, role) {
        (DeliverableLayoutKind::CtrThumbnailSplitB, ElementRole::HeroSubject) => (0.52, 0.08, 0.46, 0.84),
        (DeliverableLayoutKind::CtrThumbnailSplitB, ElementRole::Headline) => (0.04, 0.16, 0.44, 0.42),
        (DeliverableLayoutKind::CtrThumbnailBoldA, ElementRole::Headline) => (0.05, 0.06, 0.90, 0.28),
        (DeliverableLayoutKind::CtrThumbnailCloseUpC, ElementRole::HeroSubject) => (0.14, 0.05, 0.72, 0.90),
        (
            DeliverableLayoutKind::Shorts9x16
            | DeliverableLayoutKind::TikTokSafe9x16
            | DeliverableLayoutKind::Reels9x16,
            ElementRole::Headline,
        ) => (0.04, 0.02, 0.92, 0.16),
        (
            DeliverableLayoutKind::Shorts9x16
            | DeliverableLayoutKind::TikTokSafe9x16
            | DeliverableLayoutKind::Reels9x16,
            ElementRole::Subtitle,
        ) => (0.04, 0.82, 0.92, 0.14),
        (
            DeliverableLayoutKind::Shorts9x16
            | DeliverableLayoutKind::TikTokSafe9x16
            | DeliverableLayoutKind::Reels9x16,
            ElementRole::HeroSubject,
        ) => (0.08, 0.22, 0.84, 0.56),
        _ => {
            let (sx, sy, sw, sh) = src;
            (
                ((sx - crop[0]) / crop[2].max(0.01)).clamp(0.0, 1.0),
                ((sy - crop[1]) / crop[3].max(0.01)).clamp(0.0, 1.0),
                (sw / crop[2].max(0.01)).clamp(0.08, 1.0),
                (sh / crop[3].max(0.01)).clamp(0.08, 1.0),
            )
        }
    }
}

fn sanitize_unit(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        fallback
    }
}

fn sanitize_positive(v: f32, fallback: f32, max_val: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.05, max_val)
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use crate::multi_format_redirector::{
        DeliverableLayoutKind, ElementRole, MasterSceneElement, MasterSceneSpec,
        MultiFormatRedirector,
    };

    #[test]
    fn redirects_all_12_layouts_with_zero_out_of_bounds_or_zero_area() {
        let spec = MasterSceneSpec {
            title: "Launch Film".into(),
            master_width: 3840,
            master_height: 2160,
            focal_x: 0.92,
            focal_y: 0.12,
            elements: vec![
                MasterSceneElement {
                    id: "hero".into(),
                    role: ElementRole::HeroSubject,
                    norm_x: 0.65,
                    norm_y: 0.05,
                    norm_w: 0.50,
                    norm_h: 0.85,
                    priority: 10,
                    allow_reflow: true,
                },
                MasterSceneElement {
                    id: "headline".into(),
                    role: ElementRole::Headline,
                    norm_x: -0.2,
                    norm_y: 0.0,
                    norm_w: 1.4,
                    norm_h: 0.25,
                    priority: 9,
                    allow_reflow: true,
                },
                MasterSceneElement {
                    id: "badge".into(),
                    role: ElementRole::LogoBadge,
                    norm_x: 0.88,
                    norm_y: 0.88,
                    norm_w: 0.18,
                    norm_h: 0.16,
                    priority: 4,
                    allow_reflow: false,
                },
            ],
        };
        let plans = MultiFormatRedirector::redirect_all_12(&spec);
        assert_eq!(plans.len(), 12);
        for (plan, expected_kind) in plans.iter().zip(DeliverableLayoutKind::ALL_12.iter()) {
            assert_eq!(plan.kind, *expected_kind);
            assert!(plan.all_in_bounds, "out of bounds in {:?}", plan.kind);
            assert_eq!(plan.elements.len(), 3);
            for rect in &plan.elements {
                assert!(rect.width >= 1 && rect.height >= 1);
                assert!(rect.x + rect.width <= plan.width);
                assert!(rect.y + rect.height <= plan.height);
            }
        }
        // 3 CTR thumbnails have distinct crop or headline layout.
        let a = &plans[9];
        let b = &plans[10];
        let c = &plans[11];
        assert_ne!(a.elements[1].width, b.elements[1].width);
        assert!(c.crop_region_norm[2] < a.crop_region_norm[2]);
    }
}
