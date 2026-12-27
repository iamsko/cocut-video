//! Golden-image tests for CoCut's renderer (test-only crate; the library is empty).
//!
//! `tests/golden.rs` builds small procedural projects (no media files), renders one frame of each
//! through the CPU reference compositor (`cocut-render`) and compares it with a committed PNG
//! in `goldens/` using `cocut_testkit::golden`. The same scenes are composited on the GPU
//! (`cocut-gpu`) when an adapter is available and compared with the CPU result.
//!
//! Regenerate references with `COCUT_BLESS=1 cargo test -p cocut-golden`.
