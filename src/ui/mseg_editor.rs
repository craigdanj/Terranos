//! Point-and-curve editor for an MSEG shape.
//!
//! * click empty space — add a point
//! * drag a point — move it (end points only move up and down)
//! * drag a small diamond between two points — bend that segment
//! * double-click or right-click a point — delete it
//! * hold Shift while dragging — snap to a 1/16 grid

use crate::mseg::Shape;
use crate::params::MsegParams;
use egui::{pos2, vec2, Color32, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    Point(usize),
    Curve(usize, f32),
}

/// Map shape space (x 0..1, y 0..1) to the inner rect and back.
struct Space(Rect);

impl Space {
    fn to_screen(&self, x: f32, y: f32) -> Pos2 {
        pos2(self.0.left() + x * self.0.width(), self.0.bottom() - y * self.0.height())
    }
    fn to_shape(&self, p: Pos2) -> (f32, f32) {
        (
            ((p.x - self.0.left()) / self.0.width()).clamp(0.0, 1.0),
            ((self.0.bottom() - p.y) / self.0.height()).clamp(0.0, 1.0),
        )
    }
}

fn handle(s: &Shape, i: usize) -> (f32, f32) {
    let xm = (s.x[i] + s.x[i + 1]) * 0.5;
    (xm, s.eval_segment(i, 0.5))
}

trait SegEval {
    fn eval_segment(&self, i: usize, f: f32) -> f32;
}
impl SegEval for Shape {
    fn eval_segment(&self, i: usize, f: f32) -> f32 {
        self.y[i] + (self.y[i + 1] - self.y[i]) * crate::mseg::bend(f, self.c[i])
    }
}

fn snap(v: f32, on: bool) -> f32 {
    if on {
        (v * 16.0).round() / 16.0
    } else {
        v
    }
}

/// Show the editor for `m`. `playhead` (0..1) draws the live position.
/// Returns the response; `changed()` is set when the shape was edited.
pub fn mseg_editor(ui: &mut Ui, m: &MsegParams, size: Vec2, accent: Color32, playhead: Option<f32>) -> Response {
    let theme = crug::theme(ui.ctx());
    let pal = &theme.palette;
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let id = resp.id;
    let sp = Space(rect.shrink2(vec2(10.0, 10.0)));
    let mut s = Shape::from_params(m);
    let before = s;
    let shift = ui.input(|i| i.modifiers.shift);

    // what is under the pointer
    let hover_pos = resp.hover_pos();
    let pick = |s: &Shape, p: Pos2| -> Option<Grab> {
        let mut best: Option<(f32, Grab)> = None;
        for i in 0..s.n {
            let d = sp.to_screen(s.x[i], s.y[i]).distance(p);
            if d < 9.0 && best.is_none_or(|b| d < b.0) {
                best = Some((d, Grab::Point(i)));
            }
        }
        if best.is_none() {
            for i in 0..s.n - 1 {
                let (hx, hy) = handle(s, i);
                let d = sp.to_screen(hx, hy).distance(p);
                if d < 8.0 && s.x[i + 1] - s.x[i] > 0.02 {
                    return Some(Grab::Curve(i, s.c[i]));
                }
            }
        }
        best.map(|b| b.1)
    };
    let hovered = hover_pos.and_then(|p| pick(&s, p));

    // dragging
    let grab_key = id.with("grab");
    if resp.drag_started() {
        if let Some(p) = resp.interact_pointer_pos() {
            let g = pick(&s, p).or_else(|| {
                let (x, y) = sp.to_shape(p);
                s.insert(snap(x, shift), snap(y, shift)).map(Grab::Point)
            });
            ui.data_mut(|d| d.insert_temp(grab_key, g));
        }
    }
    let grab: Option<Grab> = ui.data(|d| d.get_temp(grab_key)).flatten();
    if resp.dragged() {
        if let (Some(g), Some(p)) = (grab, resp.interact_pointer_pos()) {
            match g {
                Grab::Point(i) => {
                    let (x, y) = sp.to_shape(p);
                    s.move_point(i, snap(x, shift), snap(y, shift));
                }
                Grab::Curve(i, _) => {
                    // drag up bends toward the upper side of the segment
                    let dy = -resp.drag_delta().y / sp.0.height() * 2.5;
                    let dir = if s.y[i + 1] >= s.y[i] { -1.0 } else { 1.0 };
                    s.c[i] = (s.c[i] + dy * dir).clamp(-1.0, 1.0);
                }
            }
        }
    }
    if resp.drag_stopped() {
        ui.data_mut(|d| d.remove::<Option<Grab>>(grab_key));
    }
    // clicks: add on empty space; delete with double/right click
    if resp.double_clicked() || resp.secondary_clicked() {
        if let Some(Grab::Point(i)) = hovered {
            s.remove(i);
        } else if let Some(Grab::Curve(i, _)) = hovered {
            s.c[i] = 0.0;
        }
    } else if resp.clicked() && hovered.is_none() {
        if let Some(p) = resp.interact_pointer_pos() {
            let (x, y) = sp.to_shape(p);
            s.insert(snap(x, shift), snap(y, shift));
        }
    }
    if s != before {
        s.store(m);
        resp.mark_changed();
    }

    // --- paint
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 10.0, pal.screen);
    crug::paint::inner_shadow(&p, rect, 10.0, 0.6);
    let r = sp.0;
    for i in 0..=8 {
        let x = r.left() + r.width() * i as f32 / 8.0;
        let strong = i % 2 == 0;
        p.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], Stroke::new(1.0, if strong { pal.grid } else { crug::paint::alpha(pal.grid, 0.5) }));
    }
    for i in 0..=4 {
        let y = r.top() + r.height() * i as f32 / 4.0;
        p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(1.0, crug::paint::alpha(pal.grid, 0.6)));
    }
    let n = (r.width() as usize).clamp(64, 600);
    let pts: Vec<Pos2> = (0..=n)
        .map(|k| {
            let t = k as f32 / n as f32;
            sp.to_screen(t, s.eval(t))
        })
        .collect();
    // vertical steps (two points at the same time) draw as an edge
    let mut mesh = egui::Mesh::default();
    let c_fill = crug::paint::alpha(accent, 0.16);
    for w in pts.windows(2) {
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(w[0], c_fill);
        mesh.colored_vertex(w[1], c_fill);
        mesh.colored_vertex(pos2(w[1].x, r.bottom()), crug::paint::alpha(accent, 0.02));
        mesh.colored_vertex(pos2(w[0].x, r.bottom()), crug::paint::alpha(accent, 0.02));
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
    }
    p.add(mesh);
    crug::paint::glow_curve(&p, pts, 2.0, accent, 0.5);
    // curve handles
    for i in 0..s.n - 1 {
        if s.x[i + 1] - s.x[i] <= 0.02 {
            continue;
        }
        let (hx, hy) = handle(&s, i);
        let c = sp.to_screen(hx, hy);
        let hot = matches!(hovered, Some(Grab::Curve(j, _)) if j == i) || matches!(grab, Some(Grab::Curve(j, _)) if j == i);
        let d = if hot { 5.0 } else { 3.5 };
        let diamond = vec![c + vec2(0.0, -d), c + vec2(d, 0.0), c + vec2(0.0, d), c + vec2(-d, 0.0)];
        p.add(egui::Shape::convex_polygon(diamond, if hot { accent } else { pal.screen }, Stroke::new(1.0, crug::paint::alpha(accent, 0.8))));
    }
    // points
    for i in 0..s.n {
        let c = sp.to_screen(s.x[i], s.y[i]);
        let hot = hovered == Some(Grab::Point(i)) || grab == Some(Grab::Point(i));
        p.circle_filled(c, if hot { 6.0 } else { 4.5 }, if hot { Color32::WHITE } else { accent });
        p.circle_stroke(c, if hot { 6.0 } else { 4.5 }, Stroke::new(1.0, Color32::from_black_alpha(160)));
    }
    if let Some(ph) = playhead {
        let x = r.left() + ph.clamp(0.0, 1.0) * r.width();
        p.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], Stroke::new(1.0, crug::paint::alpha(Color32::WHITE, 0.55)));
        p.circle_filled(sp.to_screen(ph, s.eval(ph)), 3.5, Color32::WHITE);
    }
    if hovered.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    resp.on_hover_text_at_pointer("Click: add point · drag: move · drag ◆: bend · double/right-click: delete · Shift: snap")
}
