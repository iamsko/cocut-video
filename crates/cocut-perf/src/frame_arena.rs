//! Reusable scratch arenas, 4096-entry L1 transfer LUT, and cooperative 60fps deadline tokens.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Number of entries in [`TransferLut4K`] (16 KiB of `f32`, resident in L1 cache).
pub const LUT_4K_LEN: usize = 4096;

/// Target wall-clock budget for a 60fps frame in microseconds (~16.667 ms).
pub const TARGET_FRAME_BUDGET_US: u64 = 16_667;

const BYTE_ALIGN: usize = 16;

/// Reusable scratch pool holding preallocated byte and `f32` buffers so audio/raster hot loops
/// avoid per-frame heap allocations.
#[derive(Clone, Debug, Default)]
pub struct FrameScratchPool {
    bytes: Vec<u8>,
    bytes_cursor: usize,
    floats: Vec<f32>,
    floats_cursor: usize,
}

impl FrameScratchPool {
    /// Preallocate a scratch pool with the requested byte and `f32` element capacities.
    pub fn new(byte_capacity: usize, f32_capacity: usize) -> Self {
        Self {
            bytes: vec![0; byte_capacity],
            bytes_cursor: 0,
            floats: vec![0.0; f32_capacity],
            floats_cursor: 0,
        }
    }

    /// Reset bump cursors to zero without releasing underlying memory.
    pub fn reset(&mut self) {
        self.bytes_cursor = 0;
        self.floats_cursor = 0;
    }

    /// Reset cursors after zeroing only the bytes/floats touched this frame.
    pub fn reset_and_zero(&mut self) {
        if self.bytes_cursor > 0 {
            let end = self.bytes_cursor.min(self.bytes.len());
            self.bytes[..end].fill(0);
        }
        if self.floats_cursor > 0 {
            let end = self.floats_cursor.min(self.floats.len());
            self.floats[..end].fill(0.0);
        }
        self.reset();
    }

    pub fn bytes_capacity(&self) -> usize {
        self.bytes.len()
    }

    pub fn f32_capacity(&self) -> usize {
        self.floats.len()
    }

    pub fn bytes_used(&self) -> usize {
        self.bytes_cursor
    }

    pub fn f32_used(&self) -> usize {
        self.floats_cursor
    }

    /// Carve a 16-byte-aligned-offset slice out of the byte arena without growing.
    pub fn alloc_bytes(&mut self, len: usize) -> Option<&mut [u8]> {
        let start = align_up(self.bytes_cursor, BYTE_ALIGN);
        let end = start.checked_add(len)?;
        if end > self.bytes.len() {
            return None;
        }
        self.bytes_cursor = end;
        Some(&mut self.bytes[start..end])
    }

    /// Carve a slice of `f32` elements out of the float arena without growing.
    pub fn alloc_f32(&mut self, len: usize) -> Option<&mut [f32]> {
        let start = self.floats_cursor;
        let end = start.checked_add(len)?;
        if end > self.floats.len() {
            return None;
        }
        self.floats_cursor = end;
        Some(&mut self.floats[start..end])
    }

    /// Obtain a reusable byte slice of at least `len` bytes (grows only during warmup).
    pub fn ensure_bytes(&mut self, len: usize) -> &mut [u8] {
        if self.bytes.len() < len {
            self.bytes.resize(len, 0);
        }
        self.bytes_cursor = self.bytes_cursor.max(len);
        &mut self.bytes[..len]
    }

    /// Obtain a reusable `f32` slice of at least `len` elements (grows only during warmup).
    pub fn ensure_f32(&mut self, len: usize) -> &mut [f32] {
        if self.floats.len() < len {
            self.floats.resize(len, 0.0);
        }
        self.floats_cursor = self.floats_cursor.max(len);
        &mut self.floats[..len]
    }

    /// Borrow two disjoint byte slices simultaneously from the arena.
    pub fn split_two_bytes(&mut self, first_len: usize, second_len: usize) -> (&mut [u8], &mut [u8]) {
        let aligned_first = align_up(first_len, BYTE_ALIGN);
        let total = aligned_first.saturating_add(second_len);
        if self.bytes.len() < total {
            self.bytes.resize(total, 0);
        }
        self.bytes_cursor = self.bytes_cursor.max(total);
        let (left, right) = self.bytes[..total].split_at_mut(aligned_first);
        (&mut left[..first_len], &mut right[..second_len])
    }

    /// Borrow two disjoint `f32` slices simultaneously from the arena.
    pub fn split_two_f32(&mut self, first_len: usize, second_len: usize) -> (&mut [f32], &mut [f32]) {
        let total = first_len.saturating_add(second_len);
        if self.floats.len() < total {
            self.floats.resize(total, 0.0);
        }
        self.floats_cursor = self.floats_cursor.max(total);
        self.floats[..total].split_at_mut(first_len)
    }
}

fn align_up(value: usize, align: usize) -> usize {
    if align == 0 {
        return value;
    }
    let rem = value % align;
    if rem == 0 { value } else { value.saturating_add(align - rem) }
}

/// 4096-entry L1-cache-friendly 1D transfer lookup table for O(1) color, gamma, and curve math.
#[derive(Clone, Debug)]
pub struct TransferLut4K {
    table: Box<[f32; LUT_4K_LEN]>,
}

impl TransferLut4K {
    /// Build a LUT by sampling `func` uniformly over `[0.0, 1.0]`.
    pub fn from_fn(mut func: impl FnMut(f32) -> f32) -> Self {
        let mut table = vec![0.0f32; LUT_4K_LEN];
        let denom = (LUT_4K_LEN - 1) as f32;
        for (i, slot) in table.iter_mut().enumerate() {
            let x = i as f32 / denom;
            *slot = func(x);
        }
        let boxed = match table.into_boxed_slice().try_into() {
            Ok(arr) => arr,
            Err(_) => Box::new([0.0f32; LUT_4K_LEN]),
        };
        Self { table: boxed }
    }

    /// Identity transfer `f(x) = x`.
    pub fn identity() -> Self {
        Self::from_fn(|x| x)
    }

    /// Power-law gamma curve `f(x) = x^gamma`.
    pub fn gamma(gamma: f32) -> Self {
        let g = gamma.max(0.01);
        Self::from_fn(|x| x.clamp(0.0, 1.0).powf(g))
    }

    /// Standard sRGB EOTF (`sRGB -> linear`).
    pub fn srgb_to_linear() -> Self {
        Self::from_fn(|c| {
            let c = c.clamp(0.0, 1.0);
            if c <= 0.040_45 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
    }

    /// Standard sRGB OETF (`linear -> sRGB`).
    pub fn linear_to_srgb() -> Self {
        Self::from_fn(|c| {
            let c = c.clamp(0.0, 1.0);
            if c <= 0.003_130_8 {
                c * 12.92
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            }
        })
    }

    /// Exposure (in EV stops) followed by midpoint contrast curve clamped to `[0.0, 1.0]`.
    pub fn exposure_and_contrast(ev: f32, contrast: f32) -> Self {
        let gain = 2.0f32.powf(ev);
        let c = contrast.max(0.0);
        Self::from_fn(|x| {
            let exposed = (x * gain).clamp(0.0, 1.0);
            ((exposed - 0.5) * c + 0.5).clamp(0.0, 1.0)
        })
    }

    /// Fixed LUT size (4096 entries).
    pub const fn len(&self) -> usize {
        LUT_4K_LEN
    }

    /// Always false for a 4096-entry LUT.
    pub const fn is_empty(&self) -> bool {
        false
    }

    /// O(1) nearest-entry lookup clamped to `[0.0, 1.0]`.
    pub fn sample(&self, x: f32) -> f32 {
        let clamped = x.clamp(0.0, 1.0);
        let idx = ((clamped * (LUT_4K_LEN - 1) as f32) + 0.5) as usize;
        self.table[idx.min(LUT_4K_LEN - 1)]
    }

    /// O(1) linearly interpolated lookup clamped to `[0.0, 1.0]`.
    pub fn sample_lerp(&self, x: f32) -> f32 {
        let clamped = x.clamp(0.0, 1.0);
        let scaled = clamped * (LUT_4K_LEN - 1) as f32;
        let i0 = (scaled as usize).min(LUT_4K_LEN - 1);
        let i1 = (i0 + 1).min(LUT_4K_LEN - 1);
        let frac = scaled - i0 as f32;
        self.table[i0] + (self.table[i1] - self.table[i0]) * frac
    }

    /// Apply the LUT in-place to a slice of normalized floats.
    pub fn apply_slice(&self, data: &mut [f32]) {
        for v in data.iter_mut() {
            *v = self.sample(*v);
        }
    }

    /// Apply the LUT in-place to RGB channels of an RGBA8 buffer, preserving alpha.
    pub fn apply_rgba_u8(&self, rgba: &mut [u8]) {
        for px in rgba.chunks_exact_mut(4) {
            for ch in 0..3 {
                let norm = px[ch] as f32 / 255.0;
                px[ch] = (self.sample(norm).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        }
    }
}

/// Cooperative cancellation token enforcing a frame budget (16.667 ms at 60fps).
#[derive(Clone, Debug)]
pub struct FrameDeadlineToken {
    started_at: Instant,
    budget: Duration,
    cancelled: Arc<AtomicBool>,
}

impl FrameDeadlineToken {
    /// Start a new deadline token with a custom frame budget.
    pub fn new(budget: Duration) -> Self {
        Self {
            started_at: Instant::now(),
            budget,
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Start a 60fps (16.667 ms) frame deadline token.
    pub fn fps_60() -> Self {
        Self::new(Duration::from_micros(TARGET_FRAME_BUDGET_US))
    }

    /// Start a 30fps (33.333 ms) frame deadline token.
    pub fn fps_30() -> Self {
        Self::new(Duration::from_micros(33_333))
    }

    /// Create an already-cancelled token (useful for deterministic unit tests).
    pub fn from_cancelled() -> Self {
        let token = Self::fps_60();
        token.cancel();
        token
    }

    /// Elapsed time since this token was created.
    pub fn elapsed(&self) -> Duration {
        self.started_at.elapsed()
    }

    /// Remaining time before expiry (`Duration::ZERO` if expired).
    pub fn remaining(&self) -> Duration {
        self.budget.saturating_sub(self.elapsed())
    }

    /// Cooperatively cancel work referencing this token.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    /// True if [`Self::cancel`] was called.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    /// True if the frame time budget has elapsed.
    pub fn is_expired(&self) -> bool {
        self.elapsed() >= self.budget
    }

    /// True when the caller should abort incremental work (cancelled or past deadline).
    pub fn should_stop(&self) -> bool {
        self.is_cancelled() || self.is_expired()
    }

    /// Share the underlying cancellation flag with worker threads.
    pub fn child_cancel_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancelled)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crate::frame_arena::{FrameDeadlineToken, FrameScratchPool, LUT_4K_LEN, TransferLut4K};

    #[test]
    fn scratch_pool_reuses_memory_without_realloc() {
        let mut pool = FrameScratchPool::new(1024, 256);
        let a = pool.alloc_bytes(100).unwrap();
        a.fill(7);
        let b = pool.alloc_bytes(64).unwrap();
        b.fill(9);
        assert!(pool.bytes_used() >= 176);

        let f = pool.alloc_f32(128).unwrap();
        f[0] = 3.5;
        assert_eq!(pool.f32_used(), 128);
        assert!(pool.alloc_f32(200).is_none());

        pool.reset_and_zero();
        assert_eq!(pool.bytes_used(), 0);
        assert_eq!(pool.f32_used(), 0);
        assert_eq!(pool.alloc_bytes(16).unwrap()[0], 0);

        let (left, right) = pool.split_two_bytes(32, 48);
        assert_eq!(left.len(), 32);
        assert_eq!(right.len(), 48);
    }

    #[test]
    fn transfer_lut_4k_round_trips_srgb_and_preserves_alpha() {
        let to_lin = TransferLut4K::srgb_to_linear();
        let to_srgb = TransferLut4K::linear_to_srgb();
        assert_eq!(to_lin.len(), LUT_4K_LEN);
        for i in 0..=10 {
            let x = i as f32 / 10.0;
            let back = to_srgb.sample_lerp(to_lin.sample_lerp(x));
            assert!((back - x).abs() < 0.005, "x={x}, back={back}");
        }

        let mut rgba = [128u8, 64, 255, 77];
        TransferLut4K::identity().apply_rgba_u8(&mut rgba);
        assert_eq!(rgba, [128, 64, 255, 77]);
    }

    #[test]
    fn frame_deadline_token_honors_cancel_and_budget() {
        let fresh = FrameDeadlineToken::new(Duration::from_secs(5));
        assert!(!fresh.should_stop());
        assert!(fresh.remaining() > Duration::from_secs(1));
        fresh.cancel();
        assert!(fresh.is_cancelled());
        assert!(fresh.should_stop());

        let zero = FrameDeadlineToken::new(Duration::ZERO);
        assert!(zero.is_expired());
        assert!(zero.should_stop());

        let cancelled = FrameDeadlineToken::from_cancelled();
        assert!(cancelled.is_cancelled());
    }
}
