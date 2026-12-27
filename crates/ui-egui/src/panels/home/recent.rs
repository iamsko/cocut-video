//! Project library with per-profile saved pins and off-thread file metadata.

use cocut_engine::recent_projects::RecentProject;
use egui::{Color32 as Color, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};
use std::{path::Path, time::Duration};

/// How long the files' details are kept before they are read again: a project saved elsewhere shows its new date
/// soon after, and the page does not touch the disk on every pass.
const REFRESH: Duration = Duration::from_secs(5);

/// What the user asked of the list in a pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum RecentAction {
    Open(String),
    Remove(String),
    Reveal(String),
    Clear,
    /// Close the open project.
    Close,
}

/// The last read of the files' details, kept in the context's memory and filled by a background read.
#[derive(Default)]
struct Read {
    /// The list the rows were read for.
    paths: Vec<String>,
    /// When that read landed; `None` before any. Not when it started: a read of a share that answers slower than
    /// [`REFRESH`] would land stale and start the next one at once, for as long as Home shows.
    at: Option<web_time::Instant>,
    rows: Vec<RecentProject>,
    /// A read is running.
    busy: bool,
}

impl Read {
    /// Whether the details of `paths` need reading at `now`.
    fn stale(&self, paths: &[String], now: web_time::Instant) -> bool {
        self.paths != paths || self.at.is_none_or(|at| now.duration_since(at) >= REFRESH)
    }

    /// Takes a finished read of `paths`.
    fn land(&mut self, paths: Vec<String>, rows: Vec<RecentProject>, now: web_time::Instant) {
        *self = Self { paths, at: Some(now), rows, busy: false };
    }
}

/// The recent projects with their details. The details are read off the UI thread when the list changed or the last
/// read is older than [`REFRESH`]: a project on a network share that stopped answering can take a long time to look
/// at, and the page keeps drawing meanwhile. Until a read lands, a changed list shows its names with the details
/// unknown.
pub(super) fn rows(ctx: &egui::Context, paths: &[String], services: &std::sync::Arc<dyn cocut_engine::Services>) -> Vec<RecentProject> {
    if paths.is_empty() {
        return vec![];
    }
    use std::sync::{Arc, Mutex};
    let id = egui::Id::unique("cocut.home.recentProjects");
    let state = ctx.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<Read>>>(id).clone());
    let Ok(mut read) = state.lock() else { return names_only(paths) };
    if !read.busy && read.stale(paths, web_time::Instant::now()) {
        read.busy = true;
        let (list, services, shared, ctx) = (paths.to_vec(), services.clone(), state.clone(), ctx.clone());
        let work = move || {
            let rows = cocut_engine::recent_projects::recent_projects(&list, &*services);
            if let Ok(mut read) = shared.lock() {
                read.land(list, rows, web_time::Instant::now());
            }
            ctx.request_repaint();
        };
        // The web has no threads, and its host cannot look at a file's details (`Services::file_entry`), so the
        // read there returns at once.
        #[cfg(not(target_arch = "wasm32"))]
        if std::thread::Builder::new().name("cocut-recent-projects".into()).spawn(work).is_err() {
            // Tried again after a while, not on every pass.
            let rows = names_only(paths);
            read.land(paths.to_vec(), rows, web_time::Instant::now());
        }
        #[cfg(target_arch = "wasm32")]
        {
            drop(read);
            work();
            return state.lock().map_or_else(|_| names_only(paths), |read| read.rows.clone());
        }
    }
    if read.paths == paths { read.rows.clone() } else { names_only(paths) }
}

/// The rows of `paths` with no file details: what a changed list shows until its read lands.
fn names_only(paths: &[String]) -> Vec<RecentProject> {
    struct Blind;
    impl cocut_engine::Services for Blind {
        fn read_file(&self, path: &str) -> std::io::Result<Vec<u8>> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, path.to_string()))
        }
        fn write_file(&self, path: &str, _: &[u8]) -> std::io::Result<()> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, path.to_string()))
        }
    }
    cocut_engine::recent_projects::recent_projects(paths, &Blind)
}

/// Pinned paths are independent of the bounded Recent list. Clearing history or
/// cycling a project off the end must not remove a person's pins.
#[derive(Clone, Default)]
struct Pins {
    paths: Vec<String>,
    error: bool,
}

impl Pins {
    fn load(file: Option<&Path>) -> Self {
        let Some(path) = file else { return Self::default() };
        match std::fs::read(path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(paths) => Self { paths, error: false },
                Err(_) => Self { error: true, ..Self::default() },
            },
            Err(e) => Self { error: e.kind() != std::io::ErrorKind::NotFound, ..Self::default() },
        }
    }

    fn toggle(&mut self, path: &str, file: Option<&Path>) -> std::io::Result<()> {
        let mut next = self.paths.clone();
        if next.iter().any(|p| p == path) {
            next.retain(|p| p != path);
        } else {
            next.insert(0, path.to_owned());
        }
        if let Some(file) = file {
            if let Some(folder) = file.parent() {
                std::fs::create_dir_all(folder)?;
            }
            let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
            std::fs::write(&tmp, serde_json::to_vec(&next)?)?;
            std::fs::rename(tmp, file)?;
        }
        self.paths = next;
        Ok(())
    }
}

fn display_time(seconds: u64) -> String {
    let stamp = cocut_engine::media_browser::format_date(seconds);
    let mut parts = stamp.split(['-', ' ', ':']);
    let year = parts.next().unwrap_or("");
    let month = parts.next().and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    let day = parts.next().unwrap_or("").trim_start_matches('0');
    let hour = parts.next().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
    let minute = parts.next().unwrap_or("00");
    let mon = ["", "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][month.min(12)];
    let suffix = if hour < 12 { "AM" } else { "PM" };
    format!("{mon} {day}, {year}, {}:{minute} {suffix}", (hour + 11) % 12 + 1)
}

fn text(p: &Painter, origin: Pos2, width: f32, value: &str, size: f32, ink: Color) {
    if width < 8. {
        return;
    }
    let font = if size >= 17. { super::font(size) } else { FontId::proportional(size) };
    let mut job = egui::text::LayoutJob::simple_singleline(value.to_owned(), font, ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let layout = p.layout_job(job);
    p.galley(origin - vec2(0., layout.size().y * 0.5), layout, ink);
}

fn file_icon(p: &Painter, at: Pos2, ink: Color) {
    let pt = |x, y| at + vec2(x, y);
    let line = Stroke::new(1.35, ink);
    p.add(egui::Shape::closed_line(vec![pt(-13., -15.), pt(4., -15.), pt(13., -6.), pt(13., 15.), pt(-13., 15.)], line));
    p.add(egui::Shape::line(vec![pt(4., -15.), pt(4., -6.), pt(13., -6.)], line));
    p.rect_stroke(Rect::from_min_max(pt(-7., -1.), pt(7., 8.)), 1, line, StrokeKind::Inside);
    for x in [-4., 4.] {
        p.line_segment([pt(x, 0.), pt(x, 7.)], line);
    }
}
fn folder_icon(p: &Painter, at: Pos2, ink: Color) {
    let pt = |x, y| at + vec2(x, y);
    p.add(egui::Shape::closed_line(vec![pt(0., -5.), pt(5., -5.), pt(7., -3.), pt(14., -3.), pt(14., 5.), pt(0., 5.)], Stroke::new(1.2, ink)));
}
fn pin_icon(p: &Painter, at: Pos2, ink: Color, active: bool) {
    let pt = |x, y| at + vec2(x, y);
    let line = Stroke::new(1.45, ink);
    let tip = pt(-2., 2.);
    p.line_segment([pt(-9., 9.), tip], line);
    let shape = vec![pt(-7., -3.), pt(-3., -3.), pt(2., -8.), pt(2., -10.), pt(10., -2.), pt(8., -2.), pt(3., 3.), pt(3., 7.)];
    if active {
        p.add(egui::Shape::convex_polygon(vec![pt(-6., -3.), pt(2., -8.), pt(8., -2.), pt(3., 6.)], ink, Stroke::NONE));
    }
    p.add(egui::Shape::closed_line(shape, line));
}

fn control(ui: &egui::Ui, r: Rect, id: egui::Id, label: &str, hover: Color, key: &str) -> egui::Response {
    let response = ui.interact(r, id, egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_author_id(key.to_owned()));
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(r, 6, hover);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(r, 6, Stroke::new(1., ui.visuals().selection.stroke.color), StrokeKind::Inside);
    }
    response
}

fn matches_search(row: &RecentProject, query: &str) -> bool {
    query.is_empty() || row.path.to_lowercase().contains(query)
}

pub(super) fn library(app: &crate::EditorApp, ui: &mut egui::Ui, rect: Rect, pinned: bool, search: &str, dark: bool) -> Option<RecentAction> {
    if rect.height() < 20. || rect.width() < 100. {
        return None;
    }
    let rgb = Color::from_rgb;
    let (ink, grey, line, hover, accent) = if dark {
        (rgb(247, 248, 250), rgb(192, 195, 201), rgb(61, 64, 70), rgb(35, 37, 42), rgb(140, 232, 209))
    } else {
        (rgb(26, 29, 36), rgb(77, 83, 93), rgb(206, 212, 220), rgb(229, 237, 238), rgb(0, 114, 92))
    };
    let file = app.session.prefs_path.as_ref().map(|p| p.with_file_name("pinned-projects.json"));
    let key = egui::Id::unique(("cocut.home.pins", &file));
    let mut pins = ui.ctx().data(|d| d.get_temp::<Pins>(key)).unwrap_or_else(|| {
        let state = Pins::load(file.as_deref());
        ui.ctx().data_mut(|d| d.insert_temp(key, state.clone()));
        state
    });
    let recent = &app.session.prefs.general.recent_projects;
    let paths = if pinned { &pins.paths } else { recent };
    let query = search.trim().to_lowercase();
    let listed: Vec<_> = rows(ui.ctx(), paths, &app.session.services).into_iter().filter(|r| matches_search(r, &query)).collect();
    let width = rect.width();
    let full = width >= 680.;
    let modified = width >= 475.;
    let first = rect.left();
    let menu_x = rect.right() - if full { 30. } else { 20. };
    let pin_x = menu_x - if full { 60. } else { 40. };
    let size_x = first + width * 0.737;
    let date_x = if full { first + width * 0.49 } else { pin_x - 190. };
    let name_end = if modified { date_x - 18. } else { pin_x - 26. };
    let header = if rect.height() > 240. { 58. } else { 40. };
    let h = rect.top() + header * 0.5;
    let p = ui.painter().with_clip_rect(rect);
    text(&p, pos2(first + 3., h), name_end - first, "Name", 15., grey);
    if modified {
        text(&p, pos2(date_x, h), 120., "Modified", 15., grey);
    }
    if full {
        text(&p, pos2(size_x, h), 80., "Size", 15., grey);
    }
    let mut body = rect;
    body.min.y += header;
    p.hline(rect.x_range(), body.top(), Stroke::new(1., line));
    if pins.error {
        text(&p, pos2(first, body.top() + 16.), width, "Could not access your pins. Check the preferences folder.", 13., ink);
        body.min.y += 32.;
    }
    if body.height() < 12. {
        return None;
    }
    if listed.is_empty() {
        let (title, tip) = if !query.is_empty() {
            ("No matching projects", "Try a different name or folder.")
        } else if pinned {
            ("No pinned projects", "Select the pin beside a recent project to keep it here.")
        } else {
            ("No recent projects", "Open a project or create one to get started.")
        };
        let center = body.center();
        if body.height() > 125. {
            if pinned {
                pin_icon(&p, center - vec2(0., 39.), accent, true);
            } else {
                file_icon(&p, center - vec2(0., 40.), grey);
            }
        }
        p.text(center, egui::Align2::CENTER_CENTER, title, FontId::proportional(17.), ink);
        if body.height() > 68. {
            p.text(center + vec2(0., 25.), egui::Align2::CENTER_CENTER, tip, FontId::proportional(13.), grey);
        }
        return None;
    }

    let mut result = None;
    let mut toggle = None;
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt("project-library"));
    child.set_clip_rect(ui.clip_rect().intersect(body));
    child.spacing_mut().item_spacing.y = 0.;
    egui::ScrollArea::vertical().id_salt(("library", pinned)).auto_shrink([false, false]).show_rows(&mut child, 82., listed.len(), |ui, range| {
        let top = ui.max_rect().top();
        for (offset, index) in range.enumerate() {
            let row = &listed[index];
            let r = Rect::from_min_size(pos2(first, top + offset as f32 * 82.), vec2(width, 82.));
            let y = r.center().y;
            let selected = pins.paths.contains(&row.path);
            let open = app.project_open() && app.session.path.as_ref() == Some(&row.path);
            let name = Path::new(&row.name).file_stem().and_then(|s| s.to_str()).unwrap_or(row.name.as_str());
            let missing = row.exists == Some(false);
            let status = if missing {
                "Missing"
            } else if open {
                "Open"
            } else {
                ""
            };
            let id = ui.make_persistent_id(("project", &row.path));
            let main = Rect::from_min_max(r.min, pos2(pin_x - 20., r.bottom()));
            let title = format!("Open {} {} {}", row.name, row.folder, status);
            let open_row = control(ui, main, id, &title, hover, &format!("home.recent.{index}"));
            let pin_label = if selected { "Unpin" } else { "Pin" };
            let pin = control(
                ui,
                Rect::from_center_size(pos2(pin_x, y), vec2(38., 38.)),
                id.with("pin"),
                &format!("{pin_label} {name}"),
                hover,
                &format!("home.pin.{index}"),
            );
            let more = control(
                ui,
                Rect::from_center_size(pos2(menu_x, y), vec2(38., 38.)),
                id.with("menu"),
                &format!("More options for {name}"),
                hover,
                &format!("home.more.{index}"),
            );
            let p = ui.painter();
            let name_x = first + if width >= 390. { 68. } else { 6. };
            if width >= 390. {
                file_icon(p, pos2(first + 25., y), if open { accent } else { ink });
            }
            text(p, pos2(name_x, y - 12.), name_end - name_x, name, if width > 920. { 20. } else { 17. }, if open { accent } else { ink });
            folder_icon(p, pos2(name_x, y + 13.), grey);
            text(p, pos2(name_x + 22., y + 13.), name_end - name_x - 22., if !modified && !status.is_empty() { status } else { &row.folder }, if width > 920. { 15. } else { 13.5 }, grey);
            if modified {
                let date = if !status.is_empty() {
                    status.to_owned()
                } else {
                    row.modified
                        .map(|seconds| {
                            let offset = app.session.persistence.as_ref().map_or(0, |state| (state.local_offset)(seconds as i64));
                            display_time(seconds.saturating_add_signed(i64::from(offset)))
                        })
                        .unwrap_or_else(|| "—".into())
                };
                let end = if full { size_x - 12. } else { pin_x - 24. };
                text(p, pos2(date_x, y), end - date_x, &date, if width > 920. { 16. } else { 14.5 }, if open { accent } else { grey });
            }
            if full {
                let bytes = row.size.map(cocut_engine::media_browser::format_size).unwrap_or_else(|| "—".into());
                text(p, pos2(size_x, y), pin_x - 21. - size_x, &bytes, if width > 920. { 16. } else { 14.5 }, ink);
            }
            pin_icon(p, pos2(pin_x, y), if selected { accent } else { grey }, selected);
            for dx in [-8., 0., 8.] {
                p.circle_filled(pos2(menu_x + dx, y), 1.9, grey);
            }
            p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1., line));
            if open_row.clicked() {
                result = Some(RecentAction::Open(row.path.clone()));
            }
            if pin.clicked() {
                toggle = Some(row.path.clone());
            }
            if open_row.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Delete)) {
                if pinned {
                    toggle = Some(row.path.clone());
                } else if !open {
                    result = Some(RecentAction::Remove(row.path.clone()));
                }
            }
            let mut menu = |ui: &mut egui::Ui| {
                ui.set_min_width(170.);
                if ui.button("Open").clicked() {
                    result = Some(RecentAction::Open(row.path.clone()));
                    ui.close();
                }
                if open && ui.button("Close project").clicked() {
                    result = Some(RecentAction::Close);
                    ui.close();
                }
                if ui.button(pin_label).clicked() {
                    toggle = Some(row.path.clone());
                    ui.close();
                }
                if ui.button("Show in folder").clicked() {
                    result = Some(RecentAction::Reveal(row.path.clone()));
                    ui.close();
                }
                if recent.contains(&row.path) {
                    ui.separator();
                    if ui.button("Remove from Recent").on_hover_text("Keep the file on disk").clicked() {
                        result = Some(RecentAction::Remove(row.path.clone()));
                        ui.close();
                    }
                    if !pinned && ui.button("Clear recent list").on_hover_text("Keep files and pins").clicked() {
                        result = Some(RecentAction::Clear);
                        ui.close();
                    }
                }
            };
            egui::Popup::menu(&more).show(&mut menu);
            open_row.context_menu(&mut menu);
            open_row.on_hover_text(&row.path);
            pin.on_hover_text(pin_label);
            more.on_hover_text("More options");
        }
    });
    if let Some(path) = toggle {
        if file.is_some() {
            pins = Pins::load(file.as_deref());
        }
        if !pins.error {
            pins.error = pins.toggle(&path, file.as_deref()).is_err();
        }
        ui.ctx().data_mut(|d| d.insert_temp(key, pins));
        ui.ctx().request_repaint();
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;

    /// A read that took longer than [`REFRESH`] still leaves that long before the next one, so a slow share isn't read
    /// without a break.
    #[test]
    fn details_are_kept_from_when_they_landed() {
        let paths = vec!["/share/a.fcproj".to_string()];
        let started = web_time::Instant::now();
        let landed = started + REFRESH * 3;
        let mut read = Read { busy: true, ..Read::default() };
        assert!(read.stale(&paths, started));
        read.land(paths.clone(), names_only(&paths), landed);
        assert!(!read.busy && !read.stale(&paths, landed));
        assert!(!read.stale(&paths, landed + REFRESH / 2));
        assert!(read.stale(&paths, landed + REFRESH));
        assert!(read.stale(&[], landed), "a changed list is read at once");
    }

    #[test]
    fn pins_survive_reopening_and_unpinning() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pins.json");
        let mut pins = Pins::load(Some(&path));
        pins.toggle("Films/A.fcproj", Some(&path)).unwrap();
        pins.toggle("Films/B.fcproj", Some(&path)).unwrap();
        assert_eq!(Pins::load(Some(&path)).paths, ["Films/B.fcproj", "Films/A.fcproj"]);
        pins.toggle("Films/A.fcproj", Some(&path)).unwrap();
        assert_eq!(Pins::load(Some(&path)).paths, ["Films/B.fcproj"]);
    }
    #[test]
    fn search_matches_project_or_parent_folder() {
        let row = RecentProject { path: "Films/Breakers.fcproj".into(), ..Default::default() };
        assert!(matches_search(&row, "films"));
        assert!(matches_search(&row, "breakers"));
        assert!(!matches_search(&row, "pizza"));
        assert_eq!(display_time(0), "Jan 1, 1970, 12:00 AM");
        assert_eq!(display_time(43200), "Jan 1, 1970, 12:00 PM");
    }
}
