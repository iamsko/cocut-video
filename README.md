# CoCut Video

Standalone video editing, Hollywood VFX, color grading, and story-planning application built in pure Rust (`#![forbid(unsafe_code)]`).

## Features

- **Timeline & NLE Engine** — Non-destructive multi-track timeline, magnetic trimming, ripple/roll/slip/slide edits, nested sequences, multicam sync, proxies, speed ramps, adjustment layers, masks, and keyframes.
- **20 Hollywood & Viral Powers (`cocut-hollywood`)** — Beat-sync cutting, kinetic captions, auto-reframe, dialogue rescue, stems separation, optical halation & film emulation, viral hooks, pacing analytics, and more.
- **9 WGSL GPU Shaders (`cocut-gpu`)** — Hardware-accelerated compositing, color grading, film grain, bloom, halation, and scopes via `wgpu`.
- **Broadcast Scopes & `.cube` LUTs (`cocut-scopes`, `cocut-color`)** — Waveform, RGB parade, vectorscope with skin-tone line, histogram, and embedded `.cube` LUT management.
- **Timeline Audio DSP (`cocut-audio-dsp`)** — Parametric EQ, compression, de-esser, voice isolation, auto-ducking, and BS.1770 / EBU R128 loudness metering (no standalone SoundForge studio).
- **Bundled Studios** — **DocuForge** (`studios/docuforge`) documentary studio and **Storyboard** (`studios/storyboard`) visual planning board, plus standalone sidecar binaries (`cocut-mod-docuforge`, `cocut-mod-board`).
- **MCP 5.0 Automation (`cocut-automation`)** — Embedded Model Context Protocol server (`CoCut-Video mcp` / `cocut-cli mcp`) with Temporal X-Ray, Hollywood powers catalog (`cocut://hollywood`), style-bible memory, and compact 6-tool gateway mode (`--compact-tools`).
- **Live Collaboration & Delta Updates (`cocut-collab`)** — Peer-to-peer co-editing with per-person undo stacks and content-addressed project sync.

## Sister Applications

CoCut Video is part of the split CoCut suite. Functionality that lived in the former monolith has moved to dedicated standalone repositories:

- **CoCut Canvas** (`cocut-canvas`) — Photo, Vector, Develop (RAW), Layout, Whiteboard, TypeForge, and Cartography.
- **CoCut 3D** (`cocut-3d`) — Motion compositing, 3D sculpting, NodeLab, Animate 2D, and StageMap.

Legacy `.fcproj` files retain embedded `motion`, `photo_docs`, `vector_docs`, and `light_catalog` payloads as verbatim JSON so projects round-trip safely.

## Building

```bash
# Release binary (Project Featherweight size-optimized profile)
cargo build --profile featherweight -p cocut

# CLI / headless MCP server
cargo build --profile featherweight -p cocut-cli

# Studio sidecars
cargo build --profile featherweight -p cocut-mod-docuforge -p cocut-mod-board
```

The desktop executable is built as `CoCut-Video` (`target/featherweight/CoCut-Video.exe` on Windows).

## MCP Usage

```bash
# Stdio MCP server driving the running desktop app or headless session
CoCut-Video mcp

# Compact 6-tool token-saver gateway over stdio
cocut-cli mcp --compact-tools

# Streamable HTTP transport
cocut-cli mcp --http 127.0.0.1:18770
```

## License & Legal

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).

- [LICENSE-MIT](LICENSE-MIT)
- [LICENSE-APACHE](LICENSE-APACHE)
- [NOTICE](NOTICE)
- [ATTRIBUTION.md](ATTRIBUTION.md)
- [DISCLAIMER.md](DISCLAIMER.md)
- [SECURITY.md](SECURITY.md)
