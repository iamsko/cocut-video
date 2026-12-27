//! Weak-laptop performance primitives for CoCut v1.0.0.
//!
//! - [`dirty_tiles`]: 64x64 pixel dirty-rect tracker and zero-allocation selective RGBA compositor.
//! - [`tile_pager`]: Content-addressed disk-backed LRU tile cache with RLE compression and 4-level mipmaps.
//! - [`frame_arena`]: Reusable scratch buffer pool, 4096-entry L1 transfer LUT, and 60fps deadline token.
//! - [`idle_governor`]: Idle studio tracker that emits unload signals to keep idle RAM near 0 MB.
//! - [`lookahead_prewarmer`]: Predictive 60fps RLE-compressed lookahead pre-warmer with strict RAM cap.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)
)]

pub mod dirty_tiles;
pub mod frame_arena;
pub mod idle_governor;
pub mod lookahead_prewarmer;
pub mod tile_pager;

pub use dirty_tiles::{DirtyTileGrid, PixelRect, TILE_SIZE, TileCoord};
pub use frame_arena::{FrameDeadlineToken, FrameScratchPool, LUT_4K_LEN, TARGET_FRAME_BUDGET_US, TransferLut4K};
pub use idle_governor::{IdleStudioGovernor, StudioBudgetConfig, StudioUsage, UnloadReason, UnloadSignal};
pub use lookahead_prewarmer::{
    DEFAULT_LOOKAHEAD_SECONDS, LookaheadConfig, LookaheadPreWarmer, LookaheadStats,
};
pub use tile_pager::{
    ContentHash, DEFAULT_MEMORY_CEILING_BYTES, DiskBackedTilePager, MIPMAP_LEVELS, MipLevel, MipmapPyramid, PagerError, PagerStats, TilePagerConfig,
    fnv1a_64, rle_compress, rle_decompress, sha256_bytes,
};
