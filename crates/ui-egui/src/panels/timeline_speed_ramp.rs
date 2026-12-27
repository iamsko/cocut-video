//! The Speed Ramp (Time Remapping) line on video clips: plots `time_remap/speed` (0%..800%)
//! directly over the clip in the Edit timeline as an interactive Bezier curve with draggable
//! keyframe diamonds.
//!
//! Vertical mapping:
//! - 0% (freeze) sits at the bottom (`0.0`)
//! - 100% (1x normal speed) sits at the middle (`0.5`)
//! - 100%..800% maps logarithmically to `0.5..1.0` so 2x (0.67), 4x (0.83), and 8x (1.0)
//!   have generous visual headroom without squashing slow-motion ramps.

use cocut_project::{Keyframe, Param, TrackItem};
use cocut_time::Tick;
use craft::timeline::ValueKey;

use super::timeline::lines::{LineData, sampled};

/// Maximum speed percentage shown at the top of the clip curve (800% = 8x).
pub const MAX_SPEED_PCT: f64 = 800.0;

fn speed_param(it: &TrackItem) -> Option<&Param> {
    it.speed_ramp()
}

/// Timeline time of un-remapped media time `m` (inverse of [`TrackItem::linear_source_time_at`]).
fn timeline_time(it: &TrackItem, m: Tick) -> Tick {
    let rel = if it.reverse {
        it.source_out().0.saturating_sub(1).saturating_sub(m.0)
    } else {
        m.0.saturating_sub(it.source_in.0)
    };
    Tick(it.start.0.saturating_add((rel as f64 / it.speed.abs().max(1e-6)).round() as i64))
}

/// Map speed percentage (`0..800+`) into normalized vertical clip position (`0.0..1.0`).
pub(crate) fn position(speed_pct: f64) -> f32 {
    if !speed_pct.is_finite() || speed_pct <= 0.0 {
        return 0.0;
    }
    let p = if speed_pct <= 100.0 {
        (speed_pct / 100.0) * 0.5
    } else {
        0.5 + (speed_pct / 100.0).ln() / (MAX_SPEED_PCT / 100.0).ln() * 0.5
    };
    (p as f32).clamp(0.0, 1.0)
}

/// Inverse of [`position`]: normalized vertical clip position (`0.0..1.0`) -> speed percentage.
pub(crate) fn speed_pct_of(pos: f32) -> f64 {
    let p = f64::from(pos).clamp(0.0, 1.0);
    if p <= 0.5 {
        (p / 0.5) * 100.0
    } else {
        100.0 * (MAX_SPEED_PCT / 100.0).powf((p - 0.5) / 0.5)
    }
}

fn speed_at(it: &TrackItem, t: Tick) -> f64 {
    speed_param(it).map_or(100.0, |p| p.scalar_at(it.linear_source_time_at(t)))
}

fn shown_keys(it: &TrackItem) -> impl Iterator<Item = (Tick, &Keyframe)> {
    let end = Tick(it.start.0.saturating_add(it.duration.0.max(0)));
    speed_param(it).into_iter().flat_map(|param| param.keyframes.iter()).filter_map(move |k| {
        let t = timeline_time(it, k.time);
        (it.start <= t && t <= end).then_some((t, k))
    })
}

/// The Speed Ramp curve of video clip `it`, or `None` when the clip has no active speed ramp.
pub(super) fn clip_line(it: &TrackItem) -> Option<LineData> {
    speed_param(it)?;
    let end = Tick(it.start.0.saturating_add(it.duration.0.max(0)));
    let keys: Vec<ValueKey> = shown_keys(it).map(|(t, k)| ValueKey::new(t, position(k.value.as_f64().unwrap_or(100.0)))).collect();
    let mut anchors = vec![it.start, end];
    anchors.extend(keys.iter().map(|k| k.at));
    let points = sampled(anchors, |t| position(speed_at(it, t)));
    Some(LineData { points, keys, name: None, key: format!("timeline.clip.{}.speed_ramp", it.id.0) })
}

/// Media time and speed percentage of each shown Speed Ramp keyframe at timeline times `at`.
pub(crate) fn keys_at(it: &TrackItem, at: &[Tick]) -> Vec<(Tick, f64)> {
    shown_keys(it).filter(|(t, _)| at.contains(t)).map(|(_, k)| (k.time, k.value.as_f64().unwrap_or(100.0))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_position_round_trips() {
        for pct in [0.0, 25.0, 50.0, 100.0, 200.0, 400.0, 800.0] {
            let back = speed_pct_of(position(pct));
            assert!((back - pct).abs() < 1e-3, "pct={pct} back={back}");
        }
        assert!((position(100.0) - 0.5).abs() < 1e-6);
    }
}
