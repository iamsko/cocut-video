//! Pure-Rust Fountain screenplay parser, spoken-word runtime estimator,
//! and 1-click Fountain-to-Storyboard visual shot strip generator.
//!
//! Supports standard Fountain 1.1 syntax: Title Page metadata, `INT.`/`EXT.`/`EST.`/`I/E.`
//! and forced `.HEADING` Scene Headings, Action, Character cues (`@Forced`, `(V.O.)`,
//! `(O.S.)`, `(CONT'D)`), Parentheticals, Dialogue, Transitions (`TO:` and `> FORCED`),
//! Sections (`#`), Synopses (`=`), Notes (`[[ ... ]]`), and Omissions (`/* ... */`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::canvas::{
    BeatKind, BoardItem, BoardItemKind, CameraMove, ConnectorArrow, DEFAULT_WPM, Rect2D, SectionColumnData,
    ShotCardData, ShotStatus, StickyNoteData, Storyboard, sanitize_duration_sec, sanitize_f64,
};

/// Built-in sample Fountain screenplay for 1-click prototyping in the Script Drawer.
pub const SAMPLE_FOUNTAIN_SCRIPT: &str = r#"Title: Midnight Signal
Author: CoCut Pre-Production
Draft date: 2026-12-20

# Hook

EXT. RAINY ROOFTOP - NIGHT

WIDE AERIAL DRONE descends through storm mist toward a glowing broadcast tower. [[VFX: Volumetric rain mist]] [[SFX: Distant thunder rumble]]

NARRATOR (V.O.)
Every signal leaves a shadow across the city skyline.

CUT TO:

# Act I - Discovery

INT. CONTROL ROOM - NIGHT

CLOSE ON the amber oscilloscope pulsing in rhythm. [[SFX: Oscilloscope hum]]

MAYA
(leaning forward)
That frequency isn't static. Someone is counting down from twelve.

DEVON
Pull the archive feed and lock the camera rig. [[VFX: Hologram waveform overlay]]

# Climax

INT. ROOFTOP ANTENNA BAY - NIGHT

HANDHELD tracking shot as Maya sprints through driving rain to throw the breaker. [[SFX: Heavy metallic breaker clunk]]

MAYA
Broadcasting on all channels now!

> FADE OUT.
"#;

/// Configurable timing model for screenplay runtime estimation.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RuntimeEstimatorConfig {
    /// Spoken dialogue rate in words per minute (typical range 130–170 WPM).
    pub spoken_wpm: f64,
    /// Visual action reading rate in words per minute (typical range 160–210 WPM).
    pub action_wpm: f64,
    /// Performance beat pause per parenthetical in seconds.
    pub parenthetical_pause_sec: f64,
    /// Duration added per explicit transition cue in seconds.
    pub transition_sec: f64,
    /// Minimum duration assigned to any generated shot card in seconds.
    pub min_shot_sec: f64,
    /// Establishing beat added at each scene heading in seconds.
    pub scene_establishing_sec: f64,
}

impl Default for RuntimeEstimatorConfig {
    fn default() -> Self {
        Self {
            spoken_wpm: DEFAULT_WPM,
            action_wpm: 185.0,
            parenthetical_pause_sec: 0.4,
            transition_sec: 0.75,
            min_shot_sec: 1.5,
            scene_establishing_sec: 1.5,
        }
    }
}

impl RuntimeEstimatorConfig {
    pub fn with_wpm(wpm: f64) -> Self {
        Self {
            spoken_wpm: sanitize_f64(wpm, DEFAULT_WPM).clamp(60.0, 300.0),
            ..Self::default()
        }
    }

    pub fn sanitized(self) -> Self {
        Self {
            spoken_wpm: sanitize_f64(self.spoken_wpm, DEFAULT_WPM).clamp(60.0, 300.0),
            action_wpm: sanitize_f64(self.action_wpm, 185.0).clamp(60.0, 360.0),
            parenthetical_pause_sec: sanitize_f64(self.parenthetical_pause_sec, 0.4).clamp(0.0, 5.0),
            transition_sec: sanitize_f64(self.transition_sec, 0.75).clamp(0.0, 10.0),
            min_shot_sec: sanitize_f64(self.min_shot_sec, 1.5).clamp(0.25, 30.0),
            scene_establishing_sec: sanitize_f64(self.scene_establishing_sec, 1.5).clamp(0.0, 15.0),
        }
    }
}

/// Individual parsed Fountain element.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FountainElement {
    Section { depth: u8, text: String },
    Synopsis { text: String },
    SceneHeading { text: String, scene_number: Option<String> },
    Action { text: String },
    Character { name: String, extension: Option<String>, dual_dialogue: bool },
    Parenthetical { text: String },
    Dialogue { text: String },
    Transition { text: String },
    Note { text: String },
}

/// A storyboard-ready shot draft extracted from a Fountain scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FountainShotDraft {
    pub title: String,
    pub scene_heading: String,
    pub duration_sec: f64,
    pub camera_move: CameraMove,
    pub lens_mm: u16,
    pub speaker: String,
    pub dialogue_vo: String,
    pub action_notes: String,
    pub vfx_cues: Vec<String>,
    pub sfx_cues: Vec<String>,
}

/// One parsed scene grouping elements, extracted cues, and shot drafts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FountainScene {
    pub index: usize,
    pub scene_number: Option<String>,
    pub heading: String,
    pub section: Option<String>,
    pub elements: Vec<FountainElement>,
    pub estimated_duration_sec: f64,
    pub dialogue_words: usize,
    pub action_words: usize,
    pub vfx_cues: Vec<String>,
    pub sfx_cues: Vec<String>,
    pub notes: Vec<String>,
    pub shots: Vec<FountainShotDraft>,
}

/// Complete parsed Fountain screenplay document with runtime estimation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FountainDocument {
    pub title_page: BTreeMap<String, String>,
    pub elements: Vec<FountainElement>,
    pub scenes: Vec<FountainScene>,
    pub total_word_count: usize,
    pub dialogue_word_count: usize,
    pub estimated_runtime_sec: f64,
}

/// Summary returned after generating storyboard cards from a Fountain script.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FountainImportSummary {
    pub title: String,
    pub scenes_count: usize,
    pub columns_created: usize,
    pub shots_created: usize,
    pub notes_created: usize,
    pub connectors_created: usize,
    pub dialogue_word_count: usize,
    pub estimated_runtime_sec: f64,
}

/// Estimate spoken-word duration in seconds for `text` at `wpm`.
pub fn estimate_spoken_duration_sec(text: &str, wpm: f64) -> f64 {
    let words = count_words(text);
    if words == 0 {
        return 0.0;
    }
    let safe_wpm = sanitize_f64(wpm, DEFAULT_WPM).clamp(60.0, 300.0);
    (words as f64) * 60.0 / safe_wpm
}

/// Count whitespace-delimited words in a string.
pub fn count_words(text: &str) -> usize {
    text.split_whitespace().filter(|tok| tok.chars().any(char::is_alphanumeric)).count()
}

/// Parse a Fountain screenplay string into structured elements, scenes, shots, and runtime estimates.
pub fn parse_fountain(input: &str, config: &RuntimeEstimatorConfig) -> FountainDocument {
    let cfg = config.sanitized();
    let normalized = strip_omissions(input).replace("\r\n", "\n").replace('\r', "\n");
    let raw_lines: Vec<&str> = normalized.lines().collect();

    let (title_page, start_idx) = parse_title_page(&raw_lines);
    let body_lines = raw_lines.get(start_idx..).unwrap_or(&[]);
    let elements = parse_body_elements(body_lines);
    let scenes = build_scenes(&elements, &cfg);

    let dialogue_word_count: usize = scenes.iter().map(|s| s.dialogue_words).sum();
    let action_word_count: usize = scenes.iter().map(|s| s.action_words).sum();
    let estimated_runtime_sec: f64 = scenes.iter().map(|s| s.estimated_duration_sec).sum();

    FountainDocument {
        title_page,
        elements,
        scenes,
        total_word_count: dialogue_word_count.saturating_add(action_word_count),
        dialogue_word_count,
        estimated_runtime_sec,
    }
}

/// Generate Beat Columns, ShotCards, StickyNotes, and directional Connectors on `board`
/// from a Fountain screenplay in 1 click (fully undoable as a single bulk operation).
pub fn generate_storyboard_from_fountain(
    board: &mut Storyboard,
    script: &str,
    config: &RuntimeEstimatorConfig,
    replace_existing: bool,
) -> FountainImportSummary {
    let cfg = config.sanitized();
    let doc = parse_fountain(script, &cfg);

    let mut items = if replace_existing { BTreeMap::new() } else { board.items.clone() };
    let mut connectors = if replace_existing { BTreeMap::new() } else { board.connectors.clone() };

    let mut next_id = items
        .keys()
        .next_back()
        .copied()
        .unwrap_or(0)
        .max(connectors.keys().next_back().copied().unwrap_or(0))
        .max(board.next_id.saturating_sub(1))
        .saturating_add(1);

    let mut alloc = || {
        let id = next_id;
        next_id = next_id.saturating_add(1);
        id
    };

    let base_x = if replace_existing {
        40.0
    } else {
        board.content_bounds().map_or(40.0, |b| b.max_x() + 120.0)
    };
    let base_y = 40.0;

    let groups = group_scenes_into_columns(&doc.scenes);
    let mut columns_created = 0usize;
    let mut shots_created = 0usize;
    let mut notes_created = 0usize;
    let mut connectors_created = 0usize;
    let mut global_shot_order = 0u32;
    let mut prev_shot_id: Option<u64> = None;

    const COL_W: f64 = 336.0;
    const COL_GAP: f64 = 44.0;
    const CARD_W: f64 = 296.0;
    const CARD_H: f64 = 204.0;
    const CARD_GAP: f64 = 24.0;
    const HEADER_H: f64 = 68.0;

    for (col_idx, (col_title, beat_kind, scenes_in_col)) in groups.into_iter().enumerate() {
        let col_x = base_x + (col_idx as f64) * (COL_W + COL_GAP);
        let total_cards: usize = scenes_in_col.iter().map(|s| s.shots.len().max(1)).sum();
        let total_notes: usize = scenes_in_col.iter().map(|s| s.notes.len()).sum();
        let col_h = HEADER_H
            + (total_cards as f64) * (CARD_H + CARD_GAP)
            + (total_notes as f64) * 136.0
            + 40.0;

        let col_id = alloc();
        items.insert(
            col_id,
            BoardItem {
                id: col_id,
                rect: Rect2D::new(col_x, base_y, COL_W, col_h.max(360.0)),
                z_index: -10,
                locked: false,
                kind: BoardItemKind::SectionColumn(SectionColumnData {
                    title: col_title,
                    beat_kind,
                    color_hex: beat_kind.default_hex().to_owned(),
                    column_order: col_idx as u32,
                    collapsed: false,
                }),
            },
        );
        columns_created += 1;

        let mut cursor_y = base_y + HEADER_H;
        for scene in scenes_in_col {
            for (shot_idx, draft) in scene.shots.iter().enumerate() {
                let letter = char::from(b'A' + (shot_idx as u8 % 26));
                let scene_tag = scene
                    .scene_number
                    .clone()
                    .unwrap_or_else(|| format!("{:02}", scene.index + 1));
                let shot_number = format!("{scene_tag}{letter}");
                let shot_id = alloc();

                items.insert(
                    shot_id,
                    BoardItem {
                        id: shot_id,
                        rect: Rect2D::new(col_x + 20.0, cursor_y, CARD_W, CARD_H),
                        z_index: 10,
                        locked: false,
                        kind: BoardItemKind::ShotCard(ShotCardData {
                            shot_number,
                            scene_heading: draft.scene_heading.clone(),
                            title: draft.title.clone(),
                            duration_sec: sanitize_duration_sec(draft.duration_sec),
                            camera_move: draft.camera_move,
                            lens_mm: draft.lens_mm,
                            speaker: draft.speaker.clone(),
                            dialogue_vo: draft.dialogue_vo.clone(),
                            action_notes: draft.action_notes.clone(),
                            vfx_cues: draft.vfx_cues.clone(),
                            sfx_cues: draft.sfx_cues.clone(),
                            thumbnail_ref: String::new(),
                            status: ShotStatus::Storyboarded,
                            beat_column_id: Some(col_id),
                            order_index: global_shot_order,
                        }),
                    },
                );
                global_shot_order = global_shot_order.saturating_add(1);
                shots_created += 1;
                cursor_y += CARD_H + CARD_GAP;

                if let Some(prev_id) = prev_shot_id {
                    let conn_id = alloc();
                    connectors.insert(
                        conn_id,
                        ConnectorArrow {
                            id: conn_id,
                            from_id: prev_id,
                            to_id: shot_id,
                            label: String::new(),
                            color_hex: "#6B8CAE".to_owned(),
                            curved: true,
                            dashed: false,
                        },
                    );
                    connectors_created += 1;
                }
                prev_shot_id = Some(shot_id);
            }

            for note_text in &scene.notes {
                let note_id = alloc();
                items.insert(
                    note_id,
                    BoardItem {
                        id: note_id,
                        rect: Rect2D::new(col_x + 28.0, cursor_y, CARD_W - 16.0, 112.0),
                        z_index: 20,
                        locked: false,
                        kind: BoardItemKind::StickyNote(StickyNoteData {
                            title: format!("Script Note · {}", scene.heading),
                            body: note_text.clone(),
                            color_hex: "#3B3424".to_owned(),
                            tags: vec!["script".to_owned()],
                        }),
                    },
                );
                notes_created += 1;
                cursor_y += 132.0;
            }
        }
    }

    if let Some(script_title) = doc.title_page.get("title")
        && !script_title.trim().is_empty()
    {
        board.title = script_title.trim().to_owned();
    }
    board.wpm = cfg.spoken_wpm;
    board.replace_contents_undoable(items, connectors, script.to_owned());

    FountainImportSummary {
        title: board.title.clone(),
        scenes_count: doc.scenes.len(),
        columns_created,
        shots_created,
        notes_created,
        connectors_created,
        dialogue_word_count: doc.dialogue_word_count,
        estimated_runtime_sec: board.total_runtime_sec(),
    }
}

/// Remove Fountain `/* ... */` multi-line omissions without ever looping infinitely.
fn strip_omissions(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];
        if let Some(end) = after_open.find("*/") {
            rest = &after_open[end + 2..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

/// Extract `[[ ... ]]` notes from a line and return `(cleaned_line, extracted_notes)`.
fn extract_inline_notes(line: &str) -> (String, Vec<String>) {
    let mut cleaned = String::with_capacity(line.len());
    let mut notes = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find("[[") {
        cleaned.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find("]]") {
            let note = after[..end].trim();
            if !note.is_empty() {
                notes.push(note.to_owned());
            }
            rest = &after[end + 2..];
        } else {
            cleaned.push_str(&rest[start..]);
            return (cleaned, notes);
        }
    }
    cleaned.push_str(rest);
    (cleaned, notes)
}

/// Parse optional Fountain title-page key/value block at the top of the file.
fn parse_title_page(lines: &[&str]) -> (BTreeMap<String, String>, usize) {
    let mut meta = BTreeMap::new();
    let mut idx = 0usize;
    while idx < lines.len() && lines[idx].trim().is_empty() {
        idx += 1;
    }
    let Some(first) = lines.get(idx) else {
        return (meta, 0);
    };
    if !looks_like_title_page_key(first) {
        return (meta, 0);
    }

    let mut current_key: Option<String> = None;
    while let Some(&raw) = lines.get(idx) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            idx += 1;
            break;
        }
        if looks_like_title_page_key(raw)
            && let Some((k, v)) = raw.split_once(':')
        {
            let key = k.trim().to_ascii_lowercase();
            meta.insert(key.clone(), v.trim().to_owned());
            current_key = Some(key);
        } else if (raw.starts_with("   ") || raw.starts_with('\t'))
            && let Some(ref key) = current_key
        {
            let entry = meta.entry(key.clone()).or_default();
            if !entry.is_empty() {
                entry.push('\n');
            }
            entry.push_str(trimmed);
        } else {
            break;
        }
        idx += 1;
    }
    (meta, idx)
}

fn looks_like_title_page_key(line: &str) -> bool {
    let Some((key, _)) = line.split_once(':') else {
        return false;
    };
    let k = key.trim().to_ascii_lowercase();
    matches!(
        k.as_str(),
        "title" | "credit" | "author" | "authors" | "source" | "draft date" | "contact" | "copyright" | "notes"
    )
}

fn parse_body_elements(lines: &[&str]) -> Vec<FountainElement> {
    let mut elements = Vec::new();
    let mut in_dialogue = false;

    for (i, &raw_line) in lines.iter().enumerate() {
        let (cleaned, inline_notes) = extract_inline_notes(raw_line);
        let trimmed = cleaned.trim();

        if trimmed.is_empty() {
            in_dialogue = false;
            for note in inline_notes {
                elements.push(FountainElement::Note { text: note });
            }
            continue;
        }

        let prev_blank = i == 0 || lines.get(i.saturating_sub(1)).is_some_and(|l| l.trim().is_empty());
        let next_blank = lines.get(i + 1).is_none_or(|l| l.trim().is_empty());

        if let Some(el) = classify_line(trimmed, prev_blank, next_blank, &mut in_dialogue) {
            elements.push(el);
        }
        for note in inline_notes {
            elements.push(FountainElement::Note { text: note });
        }
    }
    elements
}

fn classify_line(trimmed: &str, prev_blank: bool, next_blank: bool, in_dialogue: &mut bool) -> Option<FountainElement> {
    if trimmed.starts_with('#') {
        *in_dialogue = false;
        let depth = trimmed.bytes().take_while(|&b| b == b'#').count().min(6) as u8;
        let text = trimmed[depth as usize..].trim().to_owned();
        return (!text.is_empty()).then_some(FountainElement::Section { depth, text });
    }
    if let Some(rest) = trimmed.strip_prefix('=')
        && !rest.starts_with('=')
    {
        *in_dialogue = false;
        let text = rest.trim().to_owned();
        return (!text.is_empty()).then_some(FountainElement::Synopsis { text });
    }
    if let Some(forced) = trimmed.strip_prefix('!') {
        *in_dialogue = false;
        return Some(FountainElement::Action { text: forced.trim().to_owned() });
    }
    if prev_blank
        && let Some((heading, scene_number)) = parse_scene_heading(trimmed)
    {
        *in_dialogue = false;
        return Some(FountainElement::SceneHeading { text: heading, scene_number });
    }
    if let Some(transition) = parse_transition(trimmed, prev_blank, next_blank) {
        *in_dialogue = false;
        return Some(FountainElement::Transition { text: transition });
    }
    if *in_dialogue {
        if trimmed.starts_with('(') && trimmed.ends_with(')') && trimmed.len() >= 2 {
            return Some(FountainElement::Parenthetical { text: trimmed.to_owned() });
        }
        return Some(FountainElement::Dialogue { text: trimmed.to_owned() });
    }
    if prev_blank
        && !next_blank
        && let Some((name, extension, dual_dialogue)) = parse_character_cue(trimmed)
    {
        *in_dialogue = true;
        return Some(FountainElement::Character { name, extension, dual_dialogue });
    }
    Some(FountainElement::Action { text: trimmed.to_owned() })
}

fn parse_scene_heading(trimmed: &str) -> Option<(String, Option<String>)> {
    if let Some(forced) = trimmed.strip_prefix('.')
        && !forced.starts_with('.')
        && !forced.trim().is_empty()
    {
        return Some(split_scene_number(forced.trim()));
    }
    let upper = trimmed.to_ascii_uppercase();
    let prefixes = ["INT./EXT.", "INT/EXT.", "INT./EXT ", "INT/EXT ", "I/E.", "I/E ", "INT.", "INT ", "EXT.", "EXT ", "EST.", "EST "];
    if prefixes.iter().any(|p| upper.starts_with(p)) {
        return Some(split_scene_number(trimmed));
    }
    None
}

fn split_scene_number(raw: &str) -> (String, Option<String>) {
    if let Some(stripped) = raw.strip_suffix('#')
        && let Some(start) = stripped.rfind('#')
    {
        let num = stripped[start + 1..].trim();
        let head = stripped[..start].trim();
        if !num.is_empty() && !head.is_empty() {
            return (head.to_owned(), Some(num.to_owned()));
        }
    }
    (raw.to_owned(), None)
}

fn parse_transition(trimmed: &str, prev_blank: bool, next_blank: bool) -> Option<String> {
    if let Some(forced) = trimmed.strip_prefix('>') {
        if forced.trim_end().ends_with('<') {
            return None; // Centered text, not a transition
        }
        let text = forced.trim();
        return (!text.is_empty()).then(|| text.to_owned());
    }
    if prev_blank && next_blank && trimmed.ends_with("TO:") && is_all_uppercase_letters(trimmed) {
        return Some(trimmed.to_owned());
    }
    None
}

fn parse_character_cue(trimmed: &str) -> Option<(String, Option<String>, bool)> {
    let (body, dual_dialogue) = match trimmed.strip_suffix('^') {
        Some(rest) => (rest.trim_end(), true),
        None => (trimmed, false),
    };
    let (core, forced) = match body.strip_prefix('@') {
        Some(rest) => (rest.trim(), true),
        None => (body, false),
    };
    if core.is_empty() {
        return None;
    }
    let (name_part, ext_part) = if let Some(open) = core.find('(')
        && core.ends_with(')')
        && open > 0
    {
        (core[..open].trim(), Some(core[open..].trim().to_owned()))
    } else {
        (core, None)
    };
    if name_part.is_empty() {
        return None;
    }
    if !forced && !is_all_uppercase_letters(name_part) {
        return None;
    }
    Some((name_part.to_owned(), ext_part, dual_dialogue))
}

fn is_all_uppercase_letters(s: &str) -> bool {
    let mut has_alpha = false;
    for ch in s.chars() {
        if ch.is_alphabetic() {
            has_alpha = true;
            if ch.is_lowercase() {
                return false;
            }
        }
    }
    has_alpha
}

fn build_scenes(elements: &[FountainElement], cfg: &RuntimeEstimatorConfig) -> Vec<FountainScene> {
    let mut scenes: Vec<FountainScene> = Vec::new();
    let mut current_section: Option<String> = None;

    for el in elements {
        if let FountainElement::Section { text, .. } = el {
            current_section = Some(text.clone());
            continue;
        }
        if matches!(el, FountainElement::Synopsis { .. }) {
            if let Some(scene) = scenes.last_mut() {
                scene.elements.push(el.clone());
            }
            continue;
        }
        if let FountainElement::SceneHeading { text, scene_number } = el {
            scenes.push(new_scene(scenes.len(), scene_number.clone(), text.clone(), current_section.clone()));
            continue;
        }
        if scenes.is_empty() {
            scenes.push(new_scene(0, None, "OPENING SEQUENCE".to_owned(), current_section.clone()));
        }
        if let Some(scene) = scenes.last_mut() {
            scene.elements.push(el.clone());
        }
    }

    for scene in &mut scenes {
        finalize_scene_shots(scene, cfg);
    }
    scenes
}

fn new_scene(index: usize, scene_number: Option<String>, heading: String, section: Option<String>) -> FountainScene {
    FountainScene {
        index,
        scene_number,
        heading,
        section,
        elements: Vec::new(),
        estimated_duration_sec: 0.0,
        dialogue_words: 0,
        action_words: 0,
        vfx_cues: Vec::new(),
        sfx_cues: Vec::new(),
        notes: Vec::new(),
        shots: Vec::new(),
    }
}

struct SceneShotBuilder<'a> {
    heading: &'a str,
    cfg: &'a RuntimeEstimatorConfig,
    shots: Vec<FountainShotDraft>,
    pending_action: String,
    pending_vfx: Vec<String>,
    pending_sfx: Vec<String>,
    current_speaker: Option<String>,
    current_dialogue: String,
    current_pauses: f64,
}

impl<'a> SceneShotBuilder<'a> {
    fn new(heading: &'a str, cfg: &'a RuntimeEstimatorConfig) -> Self {
        Self {
            heading,
            cfg,
            shots: Vec::new(),
            pending_action: String::new(),
            pending_vfx: Vec::new(),
            pending_sfx: Vec::new(),
            current_speaker: None,
            current_dialogue: String::new(),
            current_pauses: 0.0,
        }
    }

    fn flush_dialogue(&mut self) {
        let Some(spk) = self.current_speaker.take() else {
            return;
        };
        let spk_dur = estimate_spoken_duration_sec(&self.current_dialogue, self.cfg.spoken_wpm);
        let act_dur = estimate_spoken_duration_sec(&self.pending_action, self.cfg.action_wpm);
        let dur = (spk_dur + act_dur * 0.65 + self.current_pauses).max(self.cfg.min_shot_sec);
        let cue_src = format!("{} {}", self.pending_action, self.current_dialogue);
        let (camera_move, lens_mm) = infer_camera_and_lens(&cue_src, true);
        let title = if self.pending_action.is_empty() {
            format!("{spk} Dialogue")
        } else {
            summarize_title(&self.pending_action, 44)
        };
        self.shots.push(FountainShotDraft {
            title,
            scene_heading: self.heading.to_owned(),
            duration_sec: dur,
            camera_move,
            lens_mm,
            speaker: spk,
            dialogue_vo: std::mem::take(&mut self.current_dialogue),
            action_notes: std::mem::take(&mut self.pending_action),
            vfx_cues: std::mem::take(&mut self.pending_vfx),
            sfx_cues: std::mem::take(&mut self.pending_sfx),
        });
        self.current_pauses = 0.0;
    }

    fn finish(mut self) -> Vec<FountainShotDraft> {
        self.flush_dialogue();
        if !self.pending_action.is_empty() || self.shots.is_empty() {
            let act_dur = estimate_spoken_duration_sec(&self.pending_action, self.cfg.action_wpm);
            let dur = (act_dur + self.cfg.scene_establishing_sec + self.current_pauses).max(self.cfg.min_shot_sec);
            let (camera_move, lens_mm) = infer_camera_and_lens(&self.pending_action, false);
            let title = if self.pending_action.is_empty() {
                summarize_title(self.heading, 44)
            } else {
                summarize_title(&self.pending_action, 44)
            };
            self.shots.push(FountainShotDraft {
                title,
                scene_heading: self.heading.to_owned(),
                duration_sec: dur,
                camera_move,
                lens_mm,
                speaker: String::new(),
                dialogue_vo: String::new(),
                action_notes: self.pending_action,
                vfx_cues: self.pending_vfx,
                sfx_cues: self.pending_sfx,
            });
        } else if (!self.pending_vfx.is_empty() || !self.pending_sfx.is_empty())
            && let Some(last) = self.shots.last_mut()
        {
            last.vfx_cues.extend(self.pending_vfx);
            last.sfx_cues.extend(self.pending_sfx);
        }
        self.shots
    }
}

fn finalize_scene_shots(scene: &mut FountainScene, cfg: &RuntimeEstimatorConfig) {
    let mut builder = SceneShotBuilder::new(&scene.heading, cfg);

    for el in &scene.elements {
        match el {
            FountainElement::Action { text } => {
                builder.flush_dialogue();
                scene.action_words = scene.action_words.saturating_add(count_words(text));
                append_spaced(&mut builder.pending_action, text);
            }
            FountainElement::Character { name, extension, .. } => {
                builder.flush_dialogue();
                builder.current_speaker = Some(match extension {
                    Some(ext) => format!("{name} {ext}"),
                    None => name.clone(),
                });
            }
            FountainElement::Parenthetical { .. } => {
                builder.current_pauses += cfg.parenthetical_pause_sec;
            }
            FountainElement::Dialogue { text } => {
                scene.dialogue_words = scene.dialogue_words.saturating_add(count_words(text));
                append_spaced(&mut builder.current_dialogue, text);
            }
            FountainElement::Transition { .. } => {
                builder.current_pauses += cfg.transition_sec;
            }
            FountainElement::Note { text } => match classify_note_cue(text) {
                NoteCue::Vfx(tag) => {
                    scene.vfx_cues.push(tag.clone());
                    builder.pending_vfx.push(tag);
                }
                NoteCue::Sfx(tag) => {
                    scene.sfx_cues.push(tag.clone());
                    builder.pending_sfx.push(tag);
                }
                NoteCue::Plain(note) => scene.notes.push(note),
            },
            FountainElement::Section { .. } | FountainElement::Synopsis { .. } | FountainElement::SceneHeading { .. } => {}
        }
    }

    scene.shots = builder.finish();
    scene.estimated_duration_sec = scene.shots.iter().map(|s| s.duration_sec).sum();
}

fn append_spaced(dst: &mut String, part: &str) {
    if !dst.is_empty() {
        dst.push(' ');
    }
    dst.push_str(part);
}

enum NoteCue {
    Vfx(String),
    Sfx(String),
    Plain(String),
}

fn classify_note_cue(raw: &str) -> NoteCue {
    let trimmed = raw.trim();
    let upper = trimmed.to_ascii_uppercase();
    if upper.starts_with("VFX:") || upper.starts_with("MOTION:") {
        let body = trimmed.split_once(':').map_or(trimmed, |(_, v)| v.trim());
        return NoteCue::Vfx(body.to_owned());
    }
    if upper.starts_with("SFX:") || upper.starts_with("SOUND:") || upper.starts_with("FOLEY:") {
        let body = trimmed.split_once(':').map_or(trimmed, |(_, v)| v.trim());
        return NoteCue::Sfx(body.to_owned());
    }
    NoteCue::Plain(trimmed.to_owned())
}

const CAMERA_KEYWORDS: &[(&[&str], CameraMove)] = &[
    (&["DRONE", "AERIAL"], CameraMove::Drone),
    (&["HANDHELD", "SHAKY"], CameraMove::Handheld),
    (&["STEADICAM", "GIMBAL"], CameraMove::Steadicam),
    (&["CRANE", "JIB"], CameraMove::Crane),
    (&["WHIP PAN"], CameraMove::WhipPan),
    (&["PAN"], CameraMove::Pan),
    (&["TILT"], CameraMove::Tilt),
    (&["DOLLY OUT", "PULL OUT", "PULL BACK"], CameraMove::DollyOut),
    (&["DOLLY", "PUSH IN", "CLOSE ON"], CameraMove::DollyIn),
    (&["TRACK", "TRUCK"], CameraMove::Truck),
    (&["ZOOM"], CameraMove::Zoom),
];

const LENS_KEYWORDS: &[(&[&str], u16)] = &[
    (&["EXTREME CLOSE", "ECU", "MACRO"], 100),
    (&["CLOSE ON", "CLOSE-UP", "CU "], 85),
    (&["WIDE", "ESTABLISHING", "AERIAL", "DRONE"], 24),
];

fn infer_camera_and_lens(text: &str, has_dialogue: bool) -> (CameraMove, u16) {
    let u = text.to_ascii_uppercase();
    let cam = CAMERA_KEYWORDS
        .iter()
        .find_map(|(keys, mv)| keys.iter().any(|k| u.contains(k)).then_some(*mv))
        .unwrap_or(CameraMove::Static);
    let lens = LENS_KEYWORDS
        .iter()
        .find_map(|(keys, mm)| keys.iter().any(|k| u.contains(k)).then_some(*mm))
        .unwrap_or(if has_dialogue { 50 } else { 35 });
    (cam, lens)
}

fn summarize_title(text: &str, max_chars: usize) -> String {
    let clean = text.trim();
    if clean.chars().count() <= max_chars {
        return clean.to_owned();
    }
    let truncated: String = clean.chars().take(max_chars.saturating_sub(3)).collect();
    format!("{}...", truncated.trim_end())
}

fn group_scenes_into_columns<'a>(scenes: &'a [FountainScene]) -> Vec<(String, BeatKind, Vec<&'a FountainScene>)> {
    if scenes.is_empty() {
        return vec![("Act I - Opening".to_owned(), BeatKind::ActI, Vec::new())];
    }

    let has_sections = scenes.iter().any(|s| s.section.is_some());
    if has_sections {
        let mut groups: Vec<(String, BeatKind, Vec<&'a FountainScene>)> = Vec::new();
        for scene in scenes {
            let label = scene.section.clone().unwrap_or_else(|| "Act I".to_owned());
            if let Some(last) = groups.last_mut()
                && last.0 == label
            {
                last.2.push(scene);
            } else {
                let kind = BeatKind::from_str_loose(&label);
                groups.push((label, kind, vec![scene]));
            }
        }
        return groups;
    }

    // Automatically split unsectioned scripts into clean 3-Act beat columns.
    if scenes.len() <= 2 {
        return vec![("Act I - Setup".to_owned(), BeatKind::ActI, scenes.iter().collect())];
    }
    let split1 = (scenes.len() / 3).max(1);
    let split2 = ((scenes.len() * 2) / 3).max(split1 + 1).min(scenes.len());
    vec![
        ("Act I - Setup".to_owned(), BeatKind::ActI, scenes[..split1].iter().collect()),
        ("Act II - Escalation".to_owned(), BeatKind::ActII, scenes[split1..split2].iter().collect()),
        ("Act III - Resolution".to_owned(), BeatKind::ActIII, scenes[split2..].iter().collect()),
    ]
}
