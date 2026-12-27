# CoCut Storyboard (`cocut-storyboard`)

Infinite Storyboard, Fountain Screenplay, and Shot-List Pre-Production Studio for CoCut.

## Capabilities

1. **Quadtree-Culled Infinite Canvas (`src/canvas.rs`)**
   - Flat-arena iterative 2D spatial quadtree (`SpatialQuadtree`) with dynamic bounds expansion and viewport frustum culling capable of querying 10,000+ items in sub-millisecond time.
   - Structured pre-production item types:
     - `ShotCard` (shot number, scene heading, duration, camera move, lens focal length, speaker & dialogue/VO, action notes, Motion VFX tags, SoundForge SFX cues, thumbnail/sketch ref, production status tag, beat column link)
     - `StickyNote` (freeform color-coded production notes & tags)
     - `ReferenceImage` (visual look/framing reference cards with aspect ratio & caption)
     - `PaletteChip` (color look strips for mood & continuity)
     - `SectionColumn` (Act I / Act II / Act III / Hook / Climax / Outro beat-sheet columns)
   - Directional `ConnectorArrow` links between any two board items.
   - Delta-based bounded Undo/Redo stack (`BoardOp`) avoiding full-board clones on large boards.
   - Deterministic `BTreeMap`-backed JSON serialization for collaboration and version control.
   - Live edge/center snap alignment guides and software RGBA minimap overview rendering.

2. **Pure-Rust Fountain Screenplay Parser & Runtime Estimator (`src/fountain.rs`)**
   - Zero-dependency Fountain 1.1 parser supporting Title Page metadata, `INT.`/`EXT.`/`EST.`/`I/E.` and forced `.HEADING` sluglines, Action, Character cues (including `@Forced` and `(V.O.)`/`(O.S.)` extensions), Parentheticals, Dialogue blocks, Transitions (`TO:` and forced `> TRANSITION`), Sections (`#`), Synopses (`=`), inline/standalone Notes (`[[ ... ]]`), and Omissions (`/* ... */`).
   - Configurable spoken-word WPM and action-beat duration estimator.
   - 1-click Fountain-to-Storyboard layout generator that auto-builds Beat columns, numbered `ShotCard`s (with camera/lens inference and `[[VFX: ...]]` / `[[SFX: ...]]` cue extraction), `StickyNote`s, and flow `ConnectorArrow`s.

3. **1-Click CoCut Edit Timeline Bridge (`src/timeline_bridge.rs`)**
   - Compiles ordered storyboard shots, beat columns, voiceover durations, Motion VFX tags, and SoundForge SFX cues into a deterministic `EditTimelinePlan` JSON blueprint aligned to CoCut's exact `254_016_000_000` ticks/sec timebase (`V1 Shot Placeholders`, `V2 Motion VFX`, `A1 Voiceover / Dialogue`, `A2 SoundForge SFX`, chapter markers, timed captions, audio cues, and VFX handoffs).

4. **Dark Studio `egui` Infinite Board UI (`src/ui.rs`)**
   - Smooth pan/zoom world-to-screen camera with cursor-centered wheel zoom and LOD culling.
   - Snap alignment guides, card quick-edit inspector, Beat-Sheet column headers, live Fountain Script Drawer, total runtime readout, interactive minimap, and 1-click **Build Edit Timeline** action.

5. **JSON Command API (`src/commands.rs`) & Sidecar Binary (`apps/cocut-mod-board`)**
   - Commands: `board.newBoard`, `board.addShotCard`, `board.addNote`, `board.connect`, `board.importFountainScript`, `board.queryViewport`, `board.buildEditTimelinePlan`, `board.exportShotListMarkdown` (plus column/reference/palette/move/update/delete/undo/redo helpers).

## Open-Source & Specification Inspirations

This studio is an original pure-Rust implementation drawing architectural inspiration from open specifications and MIT/Apache-2.0 patterns surveyed during design:

- **Fountain 1.1 Plain-Text Screenplay Specification** (fountain.io, MIT-style open spec): Human-readable screenplay markup rules for sluglines, dialogue, parentheticals, transitions, notes, and omissions.
- **2D Spatial Indexing & Frustum Culling (`rstar` / Quadtree patterns, MIT/Apache-2.0)**: World-to-screen camera transforms, AABB envelope queries, straddling-parent non-duplicating node storage, and sub-pixel LOD culling for 60fps rendering of 10,000+ canvas items in `egui`.
- **Visual Storyboard & Structured Board Workflows (Excalidraw MIT & Milanote-style beat columns)**: Flat ID-indexed item maps paired with spatial indices, bound directional connector arrows routed between item anchors, structured beat columns, and local-first deterministic JSON persistence.
