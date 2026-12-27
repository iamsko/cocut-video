//! 64x64 pixel dirty-tile tracking and zero-allocation selective RGBA compositing.

use serde::{Deserialize, Serialize};

/// Default tile edge length in pixels.
pub const TILE_SIZE: u32 = 64;

/// Axis-aligned rectangle in pixel coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    /// Construct a rectangle from origin and extent.
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self { x, y, width, height }
    }

    /// True when the rectangle covers zero pixels.
    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// Exclusive right edge (saturating).
    pub const fn right(&self) -> u32 {
        self.x.saturating_add(self.width)
    }

    /// Exclusive bottom edge (saturating).
    pub const fn bottom(&self) -> u32 {
        self.y.saturating_add(self.height)
    }
}

/// Grid coordinate of a tile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TileCoord {
    pub col: u32,
    pub row: u32,
}

impl TileCoord {
    /// Construct a tile coordinate.
    pub const fn new(col: u32, row: u32) -> Self {
        Self { col, row }
    }
}

/// Tracks modified pixel tiles without performing heap allocations during frame updates.
#[derive(Clone, Debug)]
pub struct DirtyTileGrid {
    width: u32,
    height: u32,
    tile_size: u32,
    cols: u32,
    rows: u32,
    flags: Vec<u8>,
    dirty_list: Vec<TileCoord>,
}

impl DirtyTileGrid {
    /// Create a grid using the default 64x64 tile size.
    pub fn new(width: u32, height: u32) -> Self {
        Self::with_tile_size(width, height, TILE_SIZE)
    }

    /// Create a grid with a custom tile edge size (clamped to at least 1 pixel).
    pub fn with_tile_size(width: u32, height: u32, tile_size: u32) -> Self {
        let tile_size = tile_size.max(1);
        let cols = if width == 0 { 0 } else { width.div_ceil(tile_size) };
        let rows = if height == 0 { 0 } else { height.div_ceil(tile_size) };
        let total = (cols as usize).saturating_mul(rows as usize);
        Self {
            width,
            height,
            tile_size,
            cols,
            rows,
            flags: vec![0; total],
            dirty_list: Vec::with_capacity(total),
        }
    }

    pub const fn width(&self) -> u32 {
        self.width
    }

    pub const fn height(&self) -> u32 {
        self.height
    }

    pub const fn tile_size(&self) -> u32 {
        self.tile_size
    }

    pub const fn cols(&self) -> u32 {
        self.cols
    }

    pub const fn rows(&self) -> u32 {
        self.rows
    }

    /// Total number of tiles in the grid.
    pub fn total_tiles(&self) -> usize {
        self.flags.len()
    }

    /// Number of tiles currently marked dirty.
    pub fn dirty_count(&self) -> usize {
        self.dirty_list.len()
    }

    /// Check whether a tile coordinate is marked dirty.
    pub fn is_dirty(&self, col: u32, row: u32) -> bool {
        let Some(idx) = self.tile_index(col, row) else {
            return false;
        };
        self.flags.get(idx).copied().unwrap_or(0) != 0
    }

    /// Mark all tiles intersecting `rect` as dirty (no heap allocations).
    pub fn mark_rect(&mut self, rect: PixelRect) {
        if rect.is_empty() || self.flags.is_empty() {
            return;
        }
        let x0 = rect.x.min(self.width);
        let y0 = rect.y.min(self.height);
        let x1 = rect.right().min(self.width);
        let y1 = rect.bottom().min(self.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let col_start = x0 / self.tile_size;
        let col_end = (x1 - 1) / self.tile_size;
        let row_start = y0 / self.tile_size;
        let row_end = (y1 - 1) / self.tile_size;
        for row in row_start..=row_end {
            for col in col_start..=col_end {
                self.mark_single(col, row);
            }
        }
    }

    /// Mark every tile in the grid dirty (no heap allocations).
    pub fn mark_all(&mut self) {
        if self.flags.is_empty() {
            return;
        }
        self.dirty_list.clear();
        self.flags.fill(1);
        for row in 0..self.rows {
            for col in 0..self.cols {
                self.dirty_list.push(TileCoord::new(col, row));
            }
        }
    }

    /// Reset all dirty flags while retaining allocated capacity.
    pub fn clear(&mut self) {
        for coord in &self.dirty_list {
            if let Some(idx) = self.tile_index(coord.col, coord.row)
                && let Some(flag) = self.flags.get_mut(idx)
            {
                *flag = 0;
            }
        }
        self.dirty_list.clear();
    }

    /// Slice of dirty tile coordinates in insertion order.
    pub fn dirty_tiles(&self) -> &[TileCoord] {
        &self.dirty_list
    }

    /// Clipped pixel bounds covered by `coord`.
    pub fn tile_rect(&self, coord: TileCoord) -> PixelRect {
        let x = coord.col.saturating_mul(self.tile_size).min(self.width);
        let y = coord.row.saturating_mul(self.tile_size).min(self.height);
        let w = self.tile_size.min(self.width.saturating_sub(x));
        let h = self.tile_size.min(self.height.saturating_sub(y));
        PixelRect::new(x, y, w, h)
    }

    /// Fraction of tiles skipped (clean) in `[0.0, 1.0]`.
    pub fn skipped_ratio(&self) -> f32 {
        let total = self.flags.len();
        if total == 0 {
            return 1.0;
        }
        let clean = total.saturating_sub(self.dirty_list.len());
        clean as f32 / total as f32
    }

    /// Copy only dirty RGBA8 tiles from `src` into `dst`. Returns the number of tiles copied.
    pub fn composite_rgba(&self, src: &[u8], dst: &mut [u8], stride_bytes: usize) -> usize {
        let mut updated = 0usize;
        for &coord in &self.dirty_list {
            let rect = self.tile_rect(coord);
            if copy_tile_rgba(src, dst, stride_bytes, rect) {
                updated += 1;
            }
        }
        updated
    }

    /// Straight-alpha composite only dirty RGBA8 tiles from `src` over `dst`.
    /// Returns the number of tiles composited.
    pub fn composite_over_rgba(&self, src: &[u8], dst: &mut [u8], stride_bytes: usize) -> usize {
        let mut updated = 0usize;
        for &coord in &self.dirty_list {
            let rect = self.tile_rect(coord);
            if blend_tile_rgba(src, dst, stride_bytes, rect) {
                updated += 1;
            }
        }
        updated
    }

    fn tile_index(&self, col: u32, row: u32) -> Option<usize> {
        if col >= self.cols || row >= self.rows {
            return None;
        }
        (row as usize).checked_mul(self.cols as usize)?.checked_add(col as usize)
    }

    fn mark_single(&mut self, col: u32, row: u32) {
        let Some(idx) = self.tile_index(col, row) else {
            return;
        };
        let Some(flag) = self.flags.get_mut(idx) else {
            return;
        };
        if *flag == 0 {
            *flag = 1;
            self.dirty_list.push(TileCoord::new(col, row));
        }
    }
}

fn row_byte_range(stride_bytes: usize, y: u32, x: u32, width: u32) -> Option<(usize, usize)> {
    let row_off = (y as usize).checked_mul(stride_bytes)?;
    let x_off = (x as usize).checked_mul(4)?;
    let len = (width as usize).checked_mul(4)?;
    let start = row_off.checked_add(x_off)?;
    let end = start.checked_add(len)?;
    Some((start, end))
}

fn copy_tile_rgba(src: &[u8], dst: &mut [u8], stride_bytes: usize, rect: PixelRect) -> bool {
    if rect.is_empty() {
        return false;
    }
    let mut touched = false;
    for y in rect.y..rect.bottom() {
        let Some((start, end)) = row_byte_range(stride_bytes, y, rect.x, rect.width) else {
            break;
        };
        let (Some(s_row), Some(d_row)) = (src.get(start..end), dst.get_mut(start..end)) else {
            break;
        };
        d_row.copy_from_slice(s_row);
        touched = true;
    }
    touched
}

fn blend_pixel_over(src: &[u8], dst: &mut [u8]) {
    let sa = src[3] as u32;
    if sa == 0 {
        return;
    }
    if sa == 255 {
        dst.copy_from_slice(src);
        return;
    }
    let inv = 255 - sa;
    let da = dst[3] as u32;
    let out_a = sa + (da * inv + 127) / 255;
    if out_a == 0 {
        dst.fill(0);
        return;
    }
    for ch in 0..3 {
        let num = src[ch] as u32 * sa * 255 + dst[ch] as u32 * da * inv;
        let den = out_a * 255;
        dst[ch] = ((num + den / 2) / den).min(255) as u8;
    }
    dst[3] = out_a.min(255) as u8;
}

fn blend_tile_rgba(src: &[u8], dst: &mut [u8], stride_bytes: usize, rect: PixelRect) -> bool {
    if rect.is_empty() {
        return false;
    }
    let mut touched = false;
    for y in rect.y..rect.bottom() {
        let Some((start, end)) = row_byte_range(stride_bytes, y, rect.x, rect.width) else {
            break;
        };
        let (Some(s_row), Some(d_row)) = (src.get(start..end), dst.get_mut(start..end)) else {
            break;
        };
        for (s_px, d_px) in s_row.chunks_exact(4).zip(d_row.chunks_exact_mut(4)) {
            blend_pixel_over(s_px, d_px);
        }
        touched = true;
    }
    touched
}

#[cfg(test)]
mod tests {
    use crate::dirty_tiles::{DirtyTileGrid, PixelRect, TILE_SIZE, TileCoord};

    #[test]
    fn dirty_grid_tracks_rect_and_skipped_ratio() {
        let mut grid = DirtyTileGrid::new(256, 256);
        assert_eq!(TILE_SIZE, 64);
        assert_eq!(grid.cols(), 4);
        assert_eq!(grid.rows(), 4);
        assert_eq!(grid.total_tiles(), 16);
        assert_eq!(grid.dirty_count(), 0);
        assert!((grid.skipped_ratio() - 1.0).abs() < f32::EPSILON);

        grid.mark_rect(PixelRect::new(10, 10, 20, 20));
        assert_eq!(grid.dirty_tiles(), &[TileCoord::new(0, 0)]);
        assert!(grid.is_dirty(0, 0));
        assert!(!grid.is_dirty(1, 0));
        assert!((grid.skipped_ratio() - 15.0 / 16.0).abs() < 1e-5);

        // Marking the same tile twice must not duplicate it.
        grid.mark_rect(PixelRect::new(5, 5, 12, 12));
        assert_eq!(grid.dirty_count(), 1);

        // Crossing a boundary marks both adjacent tiles.
        grid.mark_rect(PixelRect::new(60, 0, 10, 10));
        assert_eq!(grid.dirty_count(), 2);
        assert!(grid.is_dirty(1, 0));

        grid.clear();
        assert_eq!(grid.dirty_count(), 0);
        assert!(!grid.is_dirty(0, 0));
        assert!(!grid.is_dirty(1, 0));
    }

    #[test]
    fn selective_composite_updates_only_dirty_tiles() {
        let w = 128u32;
        let h = 128u32;
        let stride = (w * 4) as usize;
        let mut src = vec![0u8; stride * h as usize];
        let mut dst = vec![10u8; stride * h as usize];

        for px in src.chunks_exact_mut(4) {
            px.copy_from_slice(&[200, 100, 50, 255]);
        }

        let mut grid = DirtyTileGrid::new(w, h);
        grid.mark_rect(PixelRect::new(0, 0, 16, 16));
        let updated = grid.composite_rgba(&src, &mut dst, stride);
        assert_eq!(updated, 1);

        // Inside tile (0,0) was copied.
        assert_eq!(&dst[0..4], &[200, 100, 50, 255]);
        // Inside tile (1,0) stayed untouched.
        let untouched_off = 64 * 4;
        assert_eq!(&dst[untouched_off..untouched_off + 4], &[10, 10, 10, 10]);
    }

    #[test]
    fn selective_composite_over_blends_alpha_only_on_dirty_tiles() {
        let w = 64u32;
        let h = 64u32;
        let stride = (w * 4) as usize;
        let mut src = vec![0u8; stride * h as usize];
        let mut dst = vec![0u8; stride * h as usize];
        for px in dst.chunks_exact_mut(4) {
            px.copy_from_slice(&[0, 0, 255, 255]);
        }
        for px in src.chunks_exact_mut(4) {
            px.copy_from_slice(&[255, 0, 0, 128]);
        }
        let mut grid = DirtyTileGrid::with_tile_size(w, h, 32);
        grid.mark_rect(PixelRect::new(0, 0, 8, 8));
        assert_eq!(grid.composite_over_rgba(&src, &mut dst, stride), 1);
        assert!(dst[0] > 120 && dst[2] > 120 && dst[3] == 255);
        // Bottom-right tile stayed pure blue.
        let off = 40 * stride + 40 * 4;
        assert_eq!(&dst[off..off + 4], &[0, 0, 255, 255]);
    }
}
