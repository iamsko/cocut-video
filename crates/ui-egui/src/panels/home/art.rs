//! One small poster texture shared by the project list and guide. Decode just
//! once off the input thread, including on machines with a slow PNG decoder.
use egui::{Color32, Rect, TextureHandle, Ui, pos2, vec2};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Poster {
    started: bool,
    pixels: Option<egui::ColorImage>,
    texture: Option<TextureHandle>,
}

pub(super) fn poster(ui: &mut Ui, area: Rect) {
    if !ui.is_rect_visible(area) || !area.is_positive() {
        return;
    }
    let id = egui::Id::unique("cocut.home.sunset");
    let state = ui.ctx().data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<Poster>>>(id).clone());
    let mut p = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if !p.started {
        p.started = true;
        let ctx = ui.ctx().clone();
        let copy = state.clone();
        let render = move || {
            if let Ok(raw) = image::load_from_memory_with_format(include_bytes!("sunset.png"), image::ImageFormat::Png) {
                let scaled = raw.thumbnail(1050, 500).into_rgba8();
                let image = egui::ColorImage::from_rgba_unmultiplied([scaled.width() as usize, scaled.height() as usize], &scaled);
                copy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pixels = Some(image);
                ctx.request_repaint();
            }
        };
        drop(p);
        #[cfg(not(target_arch = "wasm32"))]
        let _ = std::thread::Builder::new().name("home-art".into()).spawn(render);
        #[cfg(target_arch = "wasm32")]
        render();
        p = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    }
    if let Some(pixels) = p.pixels.take() {
        p.texture = Some(ui.ctx().load_texture("cocut.home.ocean", pixels, egui::TextureOptions::LINEAR));
    }
    if let Some(tex) = &p.texture {
        let ratio = tex.aspect_ratio() / area.aspect_ratio();
        let uv = Rect::from_center_size(pos2(0.5, 0.5), vec2((1.0 / ratio).min(1.), ratio.min(1.)));
        ui.painter().image(tex.id(), area, uv, Color32::WHITE);
    } else {
        ui.painter().rect_filled(area, 4, Color32::from_rgb(45, 40, 57));
    }
}
