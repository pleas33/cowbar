//! First-run welcome card: a small popup next to the menu position, dismissed with a button.
use eframe::egui::{self, Align2, FontId, RichText, Sense, ViewportBuilder, ViewportId};

use crate::theme::Palette;

pub struct Welcome {
    pub open: bool,
}

impl Welcome {
    pub fn show(&mut self, ctx: &egui::Context, bar_height: i32, pal: &Palette) {
        if !self.open {
            return;
        }
        let ppp = ctx.pixels_per_point();
        // Sits to the right of where the start menu opens so the two never overlap.
        let pos = egui::pos2(6.0 / ppp + 450.0, (bar_height as f32 + 4.0) / ppp);
        let builder = ViewportBuilder::default()
            .with_title("moo-welcome")
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(false)
            .with_position(pos)
            .with_inner_size([400.0, 210.0]);

        let mut close = false;
        ctx.show_viewport_immediate(ViewportId::from_hash_of("moo-welcome"), builder, |ui, _| {
            let rect = ui.max_rect();
            ui.painter().rect_filled(rect, 0.0, pal.base);
            ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(1.0, pal.accent), egui::StrokeKind::Inside);
            if ui.input(|i| i.viewport().close_requested()) {
                close = true;
            }

            let inner = rect.shrink(14.0);
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            c.label(RichText::new("welcome to moo").color(pal.accent).strong().size(15.0));
            c.add_space(10.0);
            for line in [
                "click the moo button: apps, themes, power",
                "right-click it: edit config.toml",
                "changes apply as soon as you save the file",
                "script modules: see [custom.*] in the config",
                "config folder: %APPDATA%\\moo",
            ] {
                c.label(RichText::new(line).color(pal.text));
                c.add_space(3.0);
            }

            let br = egui::Rect::from_min_size(
                egui::pos2(inner.right() - 90.0, inner.bottom() - 28.0),
                egui::vec2(90.0, 28.0),
            );
            let resp = ui.interact(br, ui.scope_id().with("welcome-ok"), Sense::click());
            let fill = if resp.hovered() { pal.pink } else { pal.accent };
            ui.painter().rect_filled(br, 3.0, fill);
            ui.painter().text(br.center(), Align2::CENTER_CENTER, "got it", FontId::monospace(13.0), pal.base);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                close = true;
            }
        });
        if close {
            self.open = false;
        }
    }
}
