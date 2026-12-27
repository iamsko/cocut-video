//! Learn page with a demo shortcut and short, expandable editing guides.
use egui::{
    Align, Color32, FontFamily, FontId, Layout, Painter, Pos2, Rect, Role, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};

const GUIDES: [(&str, &str); 4] = [
    ("Make a cut", "Move the playhead and select Split. Press Space to preview."),
    ("Add text and captions", "Press T, click the preview and type a title. For subtitles, open Captions and choose Add captions."),
    (
        "Edit with a friend",
        "Choose Share, then Create & copy link. Ask your friend to open Share, choose Receive and paste the link. You both need the same version of CoCut.",
    ),
    ("Export a video", "Open Export, choose a file name and destination, then check the preview and select Export."),
];

struct Theme {
    ink: Color32,
    muted: Color32,
    line: Color32,
    row: Color32,
    expanded: Color32,
    hover: Color32,
    focus: Color32,
    heading: FontFamily,
}

impl Theme {
    fn new(ui: &Ui, dark: bool) -> Self {
        let rgb = Color32::from_rgb;
        let semibold = FontFamily::Name("semibold".into());
        let heading = if ui.painter().fonts(|f| f.definitions().families.contains_key(&semibold)) { semibold } else { FontFamily::Proportional };
        Self {
            ink: if dark { rgb(241, 241, 243) } else { rgb(25, 27, 32) },
            muted: if dark { rgb(197, 198, 202) } else { rgb(71, 76, 84) },
            line: if dark { rgb(61, 63, 67) } else { rgb(208, 212, 216) },
            row: if dark { rgb(23, 24, 27) } else { Color32::WHITE },
            expanded: if dark { rgb(30, 31, 35) } else { rgb(235, 240, 242) },
            hover: if dark { rgb(37, 39, 43) } else { rgb(226, 235, 238) },
            focus: if dark { rgb(154, 235, 206) } else { rgb(16, 107, 86) },
            heading,
        }
    }
    fn bold(&self, size: f32) -> FontId {
        FontId::new(size, self.heading.clone())
    }
}

pub(super) fn show(ui: &mut Ui, area: Rect, dark: bool, demo_open: bool) -> bool {
    if area.width() < 1. || area.height() < 1. {
        return false;
    }
    let mut page = ui.new_child(UiBuilder::new().id_salt("home.learn").max_rect(area).layout(Layout::top_down(Align::Min)));
    page.set_clip_rect(area.intersect(ui.clip_rect()));
    let theme = Theme::new(&page, dark);
    ScrollArea::vertical()
        .id_salt("learn.scroll")
        .auto_shrink([false, false])
        .max_height(area.height())
        .vertical_scroll_bar_label("Learn")
        .show(&mut page, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            let width = ui.available_width().max(1.);
            let scale = (width / 1190.).clamp(0.82, 1.);
            let compact = area.height() < 615.;
            heading(ui, &theme, "Learn", if compact { 30. } else { 39. }, width);
            ui.add_space(if compact { 12. } else { 27. * scale });
            let clicked = demo(ui, &theme, width, scale, demo_open);
            ui.add_space(if compact { 14. } else { 40. * scale });
            heading(ui, &theme, "Quick guides", 25. * scale, width);
            ui.add_space(if compact { 8. } else { 21. * scale });
            guides(ui, &theme, width, scale);
            ui.add_space(4.);
            clicked
        })
        .inner
}

fn heading(ui: &mut Ui, theme: &Theme, title: &str, size: f32, width: f32) {
    let text = ui.painter().layout(title.into(), theme.bold(size), theme.ink, width);
    let (_, r) = ui.allocate_space(vec2(width, text.size().y));
    let response = ui.interact(r, ui.scope_id().with(title), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Heading, true, title));
    ui.painter().galley(r.min, text, theme.ink);
}

fn demo(ui: &mut Ui, theme: &Theme, width: f32, scale: f32, demo_open: bool) -> bool {
    let stacked = width < 650.;
    let gap = if stacked { 0. } else { width * 0.034 };
    let image_w = if stacked { width } else { (width * 0.601).round() };
    let image_h = (image_w / 2.30).round().min(420.);
    let intro_x = if stacked { 0. } else { image_w + gap };
    let intro_y = if stacked { image_h + 20. } else { 12. * scale };
    let text_w = (width - intro_x).max(1.);
    let title = "Your first edit";
    let intro = "Explore a timeline with video, music and transitions.";
    let name = if demo_open { "Return to demo" } else { "Open demo" };
    let title_g = ui.painter().layout(title.into(), theme.bold(34. * scale), theme.ink, text_w);
    let desc_g = ui.painter().layout(intro.into(), FontId::proportional(19. * scale), theme.muted, text_w);
    let desc_y = intro_y + title_g.size().y + 16. * scale;
    let button_y = desc_y + desc_g.size().y + 32. * scale;
    let button_ink = Color32::from_rgb(9, 24, 22);
    let label = ui.painter().layout_no_wrap(name.into(), theme.bold(18. * scale), button_ink);
    let button_size = vec2((label.size().x + 76. * scale).min(text_w), 46. * scale);
    let (_, r) = ui.allocate_space(vec2(width, image_h.max(button_y + button_size.y)));
    let poster = Rect::from_min_size(r.min, vec2(image_w, image_h));
    if ui.is_rect_visible(poster) {
        super::art::poster(ui, poster);
    }
    let start = r.min + vec2(intro_x, intro_y);
    let descrip = r.min + vec2(intro_x, desc_y);
    let title_r = ui.interact(Rect::from_min_size(start, title_g.size()), ui.scope_id().with("demo.title"), Sense::hover());
    title_r.widget_info(|| WidgetInfo::labeled(Role::Heading, true, title));
    ui.painter().galley(start, title_g, theme.ink);
    ui.painter().galley(descrip, desc_g, theme.muted);
    let button = Rect::from_min_size(r.min + vec2(intro_x, button_y), button_size);
    let response = ui.interact(button, ui.scope_id().with("demo.open"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), name));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_author_id("home.file.openDemoProject".to_owned());
        node.set_description(intro);
    });
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    let mint = if response.is_pointer_button_down_on() {
        Color32::from_rgb(121, 211, 181)
    } else if response.hovered() {
        Color32::from_rgb(177, 247, 222)
    } else {
        Color32::from_rgb(154, 235, 206)
    };
    ui.painter().rect_filled(button, 7, mint);
    if response.has_focus() {
        ui.painter().rect_stroke(button.expand(3.), 8, Stroke::new(1.5, theme.focus), StrokeKind::Inside);
    }
    let p = ui.painter().with_clip_rect(button);
    let play = button.center() - vec2((label.size().x + 28. * scale) * 0.5, 0.);
    let point = |x, y| play + vec2(x, y) * scale;
    p.add(Shape::convex_polygon(vec![point(0., -8.5), point(15., 0.), point(0., 8.5)], button_ink, Stroke::NONE));
    p.galley(point(30., 0.) - vec2(0., label.size().y * 0.5), label, button_ink);
    response.clicked()
}

fn guides(ui: &mut Ui, theme: &Theme, width: f32, scale: f32) {
    let key = ui.scope_id().with("learn.expanded");
    let current = ui.ctx().data(|d| d.get_temp::<usize>(key)).unwrap_or(0);
    let gutter = if width < 480. { 46. } else { 82. * scale };
    let text_w = (width - gutter - 52. * scale).max(1.);
    let border = Stroke::new(1., theme.line);
    for (index, (name, detail)) in GUIDES.iter().copied().enumerate() {
        let expanded = index == current;
        let title = ui.painter().layout(name.into(), theme.bold(19. * scale), theme.ink, text_w);
        let caption = expanded.then(|| ui.painter().layout(detail.into(), FontId::proportional(16.5 * scale), theme.muted, text_w));
        let head_h = (55. * scale).max(title.size().y + 16.);
        let height = head_h + caption.as_ref().map_or(0., |g| g.size().y + 21. * scale);
        let (_, row) = ui.allocate_space(vec2(width, height));
        let response = ui.interact(row, key.with(index), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        response.widget_info(|| WidgetInfo::labeled(Role::DisclosureTriangle, ui.is_enabled(), name));
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_author_id(format!("home.guide.{index}"));
            node.set_expanded(expanded);
            if expanded {
                node.set_description(detail);
            }
        });
        if response.gained_focus() {
            response.scroll_to_me(None);
        }
        if response.clicked() {
            ui.ctx().data_mut(|d| d.insert_temp(key, if expanded { GUIDES.len() } else { index }));
            ui.ctx().request_repaint();
        }
        if !ui.is_rect_visible(row) {
            continue;
        }
        let p = ui.painter();
        p.rect_filled(
            row,
            0,
            if response.hovered() {
                theme.hover
            } else if expanded {
                theme.expanded
            } else {
                theme.row
            },
        );
        p.line_segment([row.left_top(), row.right_top()], border);
        if index + 1 == GUIDES.len() {
            p.line_segment([row.left_bottom(), row.right_bottom()], border);
        }
        if response.has_focus() {
            p.rect_stroke(row.shrink(1.), 0, Stroke::new(1.5, theme.focus), StrokeKind::Inside);
        }
        let cy = row.top() + head_h * 0.5;
        guide_icon(p, index, pos2(row.left() + gutter * 0.46, cy), scale, theme.ink);
        p.galley(pos2(row.left() + gutter, cy - title.size().y * 0.5), title, theme.ink);
        if let Some(caption) = caption {
            p.galley(row.min + vec2(gutter, head_h), caption, theme.muted);
        }
        let center = pos2(row.right() - 29. * scale, cy);
        let dir = if expanded { -1. } else { 1. };
        p.line(
            vec![center + vec2(-7., -3.5 * dir) * scale, center + vec2(0., 3.5 * dir) * scale, center + vec2(7., -3.5 * dir) * scale],
            Stroke::new(1.6, theme.ink),
        );
    }
}

fn guide_icon(p: &Painter, index: usize, center: Pos2, scale: f32, color: Color32) {
    let stroke = Stroke::new(1.6 * scale, color);
    let pt = |x, y| center + vec2(x, y) * scale;
    let line = |points: &[(f32, f32)]| {
        p.line(points.iter().map(|&(x, y)| pt(x, y)).collect(), stroke);
    };
    match index {
        0 => {
            for s in [-1., 1.] {
                p.circle_stroke(pt(6.5 * s, 6.5), 3.5 * scale, stroke);
                line(&[(4. * s, 4.), (-9. * s, -10.)]);
            }
        }
        1 => {
            line(&[(-9., -5.), (-9., -9.), (9., -9.), (9., -5.)]);
            line(&[(0., -9.), (0., 10.)]);
            line(&[(-4., 10.), (4., 10.)]);
        }
        2 => {
            p.circle_stroke(pt(-5., -6.), 4.2 * scale, stroke);
            p.circle_stroke(pt(7., -3.5), 3.2 * scale, stroke);
            line(&[(-13., 10.), (-13., 7.), (-12., 4.5), (-9., 2.5), (-6., 2.), (-3., 2.), (0., 3.), (2., 5.), (3., 7.), (3., 10.)]);
            line(&[(5., 3.), (8., 3.), (11., 4.), (13., 6.5), (13., 10.)]);
        }
        _ => {
            line(&[(-9., 2.), (-9., 10.), (9., 10.), (9., 2.)]);
            line(&[(0., 5.), (0., -10.)]);
            line(&[(-5.5, -4.5), (0., -10.), (5.5, -4.5)]);
        }
    }
}
