//! First-run welcome card with a one-time "start cowbar with Windows?" question.
use eframe::egui::{self, Align2, FontId, RichText, Sense, ViewportBuilder, ViewportId};

use crate::theme::Palette;

pub struct Welcome {
    pub open: bool,
}

impl Welcome {
    /// Returns Some(true/false) once, when the user answers the startup question.
    pub fn show(&mut self, ctx: &egui::Context, bar_height: i32, pal: &Palette) -> Option<bool> {
        if !self.open {
            return None;
        }
        let ppp = ctx.pixels_per_point();
        // Sits to the right of where the start menu opens so the two never overlap.
        let pos = egui::pos2(6.0 / ppp + 450.0, (bar_height as f32 + 4.0) / ppp);
        let builder = ViewportBuilder::default()
            .with_drag_and_drop(false) // RegisterDragDrop can stall seconds on COM: only the bar and Themes take drops
            .with_title("cowbar-welcome")
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(false)
            .with_position(pos)
            .with_inner_size([400.0, 270.0]);

        let mut close = false;
        let mut answer: Option<bool> = None;
        ctx.show_viewport_immediate(
            ViewportId::from_hash_of("cowbar-welcome"),
            builder,
            |ui, _| {
                let rect = ui.max_rect();
                ui.painter().rect_filled(rect, 0.0, pal.base);
                ui.painter().rect_stroke(
                    rect,
                    0.0,
                    egui::Stroke::new(1.0, pal.accent),
                    egui::StrokeKind::Inside,
                );
                if ui.input(|i| i.viewport().close_requested()) {
                    close = true;
                }

                let inner = rect.shrink(14.0);
                let mut c = ui.new_child(egui::UiBuilder::new().max_rect(inner));
                c.label(
                    RichText::new("welcome to cowbar")
                        .color(pal.accent)
                        .strong()
                        .size(15.0),
                );
                c.add_space(10.0);
                for line in [
                    "click the cowbar button: apps, settings, power",
                    "right-click the bar: themes, edit config.toml",
                    "win+space: menu    win+1..9: focus app N",
                    "win+ctrl+t: new desktop    win+ctrl+1..9: go to desktop",
                    "changes apply as soon as you save the file",
                    "config folder: %APPDATA%\\cowbar",
                ] {
                    c.label(RichText::new(line).color(pal.text));
                    c.add_space(3.0);
                }

                c.add_space(8.0);
                c.label(
                    RichText::new("start cowbar with windows?")
                        .color(pal.pink)
                        .strong(),
                );

                // Yes / No, bottom right.
                let (bw, bh, gap) = (90.0, 28.0, 8.0);
                let y = inner.bottom() - bh;
                let yes = egui::Rect::from_min_size(
                    egui::pos2(inner.right() - bw * 2.0 - gap, y),
                    egui::vec2(bw, bh),
                );
                let no = egui::Rect::from_min_size(
                    egui::pos2(inner.right() - bw, y),
                    egui::vec2(bw, bh),
                );
                for (rc, label, id, value, primary) in [
                    (yes, "yes", "welcome-yes", true, true),
                    (no, "no thanks", "welcome-no", false, false),
                ] {
                    let resp = ui.interact(rc, ui.scope_id().with(id), Sense::click());
                    let fill = match (primary, resp.hovered()) {
                        (true, true) => pal.pink,
                        (true, false) => pal.accent,
                        (false, true) => pal.surface1,
                        (false, false) => pal.surface0,
                    };
                    let fg = if primary { pal.base } else { pal.text };
                    ui.painter().rect_filled(rc, 3.0, fill);
                    ui.painter().text(
                        rc.center(),
                        Align2::CENTER_CENTER,
                        label,
                        FontId::monospace(13.0),
                        fg,
                    );
                    if resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        answer = Some(value);
                        close = true;
                    }
                }
            },
        );
        if close {
            self.open = false;
        }
        answer
    }
}
