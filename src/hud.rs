// SPDX-License-Identifier: AGPL-3.0-or-later
use egui::{Context, Pos2, Rect};
use glam::Vec2;
use vcity::controls::{Action, Session};
pub const MIN_WIDTH: f32 = 1024.;
pub const MIN_HEIGHT: f32 = 668.;
#[derive(Default)]
pub struct Hits(Vec<(Rect, Action)>);
impl Hits {
    pub fn at(&self, p: Vec2) -> Option<Action> {
        self.0
            .iter()
            .rev()
            .find(|(r, _)| r.contains(Pos2::new(p.x, p.y)))
            .map(|(_, a)| *a)
    }
}
use Action::*;
use egui::{Align2, Color32 as Color, FontId, Painter, StrokeKind, pos2, vec2};
use vcity::view::Layout;
use vcity_sim::Works;
const INK: Color = Color::from_rgb(22, 39, 52);
const CARD: Color = Color::from_rgb(29, 48, 62);
const SOFT: Color = Color::from_rgb(48, 69, 82);
const MUTED: Color = Color::from_rgb(179, 199, 209);
const WHITE: Color = Color::from_rgb(246, 249, 248);
const SUN: Color = Color::from_rgb(255, 201, 72);
const MINT: Color = Color::from_rgb(104, 225, 182);
const RED: Color = Color::from_rgb(255, 140, 109);
const SKY: Color = Color::from_rgb(81, 205, 252);

fn money(v: u32) -> String {
    if v >= 1000 {
        format!("{}.{:03} €", v / 1000, v % 1000)
    } else {
        format!("{v} €")
    }
}
fn time(sec: f32) -> String {
    let t = 7 * 3600 + 30 * 60 + sec as u32;
    format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
}
fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
struct Hud<'a> {
    p: Painter,
    hover: Pos2,
    hits: Hits,
    ui: &'a Layout,
}
impl Hud<'_> {
    fn text(&self, at: Pos2, align: Align2, size: f32, text: impl ToString, color: Color) {
        self.p
            .text(at, align, text, FontId::proportional(size), color);
    }
    fn left(&self, x: f32, y: f32, sz: f32, text: impl ToString, c: Color) {
        self.text(pos2(x, y), Align2::LEFT_CENTER, sz, text, c)
    }
    fn right(&self, x: f32, y: f32, sz: f32, text: impl ToString, c: Color) {
        self.text(pos2(x, y), Align2::RIGHT_CENTER, sz, text, c)
    }
    fn fill(&self, r: Rect, rad: f32, c: Color) {
        self.p.rect_filled(r, rad, c);
    }
    fn card(&mut self, r: Rect) {
        let radius = self.ui.radius;
        for i in [3., 6., 10.] {
            self.fill(
                r.translate(vec2(0., i * 0.55)).expand(i * 0.7),
                radius + i * 0.7,
                Color::from_black_alpha(16),
            );
        }
        self.fill(r, radius, Color::from_rgba_unmultiplied(19, 35, 47, 247));
        self.p.rect_stroke(
            r,
            radius,
            (1., Color::from_white_alpha(34)),
            StrokeKind::Inside,
        );
        self.hits.0.push((r, Block));
    }
    fn btn(&mut self, r: Rect, label: &str, act: Action, fg: Color, bg: Color) {
        self.fill(r, self.ui.radius * 0.52, bg);
        if act != Block && r.contains(self.hover) {
            self.fill(r, self.ui.radius * 0.52, Color::from_white_alpha(35));
        }
        let big = matches!(act, Lane(_) | Green(_) | Zoom(_) | Panel | Help);
        self.text(
            r.center(),
            Align2::CENTER_CENTER,
            self.ui.unit * if big { 1.4 } else { 1.04 },
            label,
            fg,
        );
        self.hits.0.push((r, act));
    }
    fn bar(&self, r: Rect, n: f32, c: Color) {
        self.fill(r, r.height() / 2., SOFT);
        self.fill(
            Rect::from_min_size(r.min, vec2(r.width() * n.clamp(0., 1.), r.height())),
            r.height() / 2.,
            c,
        );
    }
    fn map(&mut self, s: &Session, size: Vec2) {
        let r = &s.view.road;
        let g = &s.game;
        let project = |x, z, y| {
            let p = s.cam.project(size, glam::vec3(x, y, z));
            pos2(p.x, p.y)
        };
        let u = self.ui.unit;
        if s.panel && !g.sim.finished() {
            let (z, x) = (r.halt_z, r.turn_x);
            let end = z + g.draft.lane as f32;
            let a = project(x, z, 0.);
            let b = project(x, end, 0.);
            let width = (a - project(r.through_x, z, 0.)).length() * 0.77;
            let [_, red, green, blue] = u32::from_str_radix(&r.lane_highlight, 16)
                .unwrap()
                .to_be_bytes();
            let color = Color::from_rgb(red, green, blue);
            let axis = (b - a).normalized();
            let cross = axis.rot90();
            for side in [-1., 1.] {
                let offset = cross * width * 0.5 * side;
                self.p.line_segment([a + offset, b + offset], (2., color));
            }
            self.p.line_segment(
                [a, b],
                (width, Color::from_rgba_unmultiplied(255, 181, 22, 32)),
            );
            let rr = Rect::from_center_size(b, egui::Vec2::splat(u * 2.7));
            self.p.circle(
                b,
                if rr.contains(self.hover) { u * 1.14 } else { u },
                SUN,
                (2.5, INK),
            );
            for i in [-1., 0., 1.] {
                let center = b + i * axis * u * 0.27;
                self.p.line_segment(
                    [center - cross * u * 0.39, center + cross * u * 0.39],
                    (2., INK),
                );
            }
            let mut at = b + cross * u * 3.65;
            if at.y > size.y - self.ui.margin - self.ui.top - u * 1.65 {
                at = b - cross * u * 3.65;
            }
            self.fill(Rect::from_center_size(at, vec2(u * 4., u * 1.85)), 8., INK);
            self.text(
                at,
                Align2::CENTER_CENTER,
                u,
                format!("{} m", g.draft.lane),
                SUN,
            );
            self.hits.0.push((rr, DragLane));
        }
        for bus in g.sim.vehicles().filter(|v| v.bus) {
            let (pos, _) = vcity::street::pose(r, bus);
            let at = project(pos.x, pos.y, r.crosswalk);
            let center = at + vec2(u * 1.85, -u * 1.35);
            self.p.line_segment([at, center], (2., INK));
            let badge = Rect::from_center_size(center, vec2(u * 2.6, u * 1.65));
            self.fill(badge.expand(2.), 7., INK);
            self.fill(badge, 6., SKY);
            self.text(center, Align2::CENTER_CENTER, u, "42", INK);
        }
    }
    fn clock(&mut self, s: &Session, size: Vec2) {
        let u = self.ui;
        let g = &s.game;
        let (m, h, w, gap, b) = (u.margin, u.top, u.width, u.gap, u.button);
        let y = m + h / 2.;
        let logo = rect(m, m, w * 0.85, h);
        self.card(logo);
        let icon = pos2(m + h / 2., y);
        self.fill(
            Rect::from_center_size(icon, egui::Vec2::splat(b * 0.85)),
            10.,
            SUN,
        );
        for i in [-1., 1.] {
            self.p.line_segment(
                [
                    icon + vec2(i * b * 0.22, -b * 0.16),
                    icon + vec2(0., b * 0.2),
                ],
                (4., INK),
            );
        }
        self.left(m + h, y, 22., "vCity", WHITE);
        self.left(m + h * 2.25, y, 15., "Altstadtbrücke", MUTED);
        let len = b * (u.speed.len() as f32 + 3.6);
        let x = (size.x - len) * 0.5;
        self.card(rect(x, m, len, h));
        self.left(x + gap * 1.5, y, 19., time(g.sim.seconds()), WHITE);
        let paused = g.paused || g.sim.finished();
        let pr = Rect::from_center_size(pos2(x + b * 2.9, y), egui::Vec2::splat(b * 0.88));
        self.btn(
            pr,
            "",
            if g.sim.finished() { Block } else { Play },
            INK,
            if paused { SUN } else { SOFT },
        );
        let c = pr.center();
        if paused {
            self.p.add(egui::Shape::convex_polygon(
                vec![c + vec2(-5., -7.), c + vec2(-5., 7.), c + vec2(7., 0.)],
                INK,
                egui::Stroke::NONE,
            ));
        } else {
            for dx in [-4., 4.] {
                self.fill(
                    Rect::from_center_size(c + vec2(dx, 0.), vec2(3.5, 14.)),
                    1.,
                    WHITE,
                );
            }
        }
        for (i, speed) in u.speed.iter().enumerate() {
            let active = g.speed == i && !paused;
            let r = Rect::from_center_size(
                pos2(x + b * (3.92 + i as f32), y),
                egui::Vec2::splat(b * 0.9),
            );
            self.btn(
                r,
                &format!("{speed}×"),
                if g.sim.finished() { Block } else { Speed(i) },
                if active { INK } else { MUTED },
                if active { SUN } else { Color::TRANSPARENT },
            );
        }
        let end = size.x - m;
        let budget = rect(end - w * 0.77, m, w * 0.77, h);
        self.card(budget);
        self.left(budget.left() + m, y, u.unit, "Baubudget", MUTED);
        self.right(end - m, y, 20., money(g.sim.budget()), WHITE);
    }
    fn tools(&mut self, s: &Session, size: Vec2) {
        let u = self.ui;
        let (m, g, b, h) = (u.margin, u.gap, u.button, u.top);
        let y = size.y - m - h;
        let items = [
            ("−", Zoom(1.2)),
            ("+", Zoom(1. / 1.2)),
            ("‹", Rotate(-15.)),
            ("›", Rotate(15.)),
        ];
        let width = b * 9.5;
        self.card(rect(m, y, width, h));
        for (i, (label, action)) in items.iter().enumerate() {
            self.btn(
                rect(m + g * 0.65 + b * i as f32, y + (h - b) / 2., b * 0.92, b),
                label,
                *action,
                WHITE,
                SOFT,
            );
        }
        let front = m + b * 4.25;
        self.btn(
            rect(front, y + (h - b) / 2., b * 2.65, b),
            if s.above { "3D-Ansicht" } else { "Draufsicht" },
            Above,
            if s.above { SUN } else { WHITE },
            CARD,
        );
        self.btn(
            rect(front + b * 2.77, y + (h - b) / 2., b * 2.27, b),
            "Zentrieren",
            Home,
            WHITE,
            CARD,
        );
        let restart = rect(m + width + g, y, b * 2.75, h);
        self.card(restart);
        self.btn(
            restart.shrink(5.),
            "Neustart",
            Restart,
            WHITE,
            Color::TRANSPARENT,
        );
        if s.game.sim.finished() {
            return;
        }
        let help = rect(restart.right() + g, y, h, h);
        self.card(help);
        self.btn(
            help.shrink(5.),
            if s.help { "×" } else { "?" },
            Help,
            if s.help { SUN } else { WHITE },
            Color::TRANSPARENT,
        );
        if s.help {
            self.help(y - g);
        }
    }

    fn help(&mut self, bottom: f32) {
        let u = self.ui;
        let m = u.margin;
        let rows = [
            ("Karte bewegen", "Ziehen"),
            ("Drehen & neigen", "Rechts ziehen"),
            ("Zoom", "Scrollen"),
            ("Spurlänge", "Pfeil links / rechts"),
            ("Grünzeit", "Pfeil ab / auf"),
            ("Übernehmen", "Enter"),
            ("Verwerfen", "Esc"),
            ("Pause", "Leertaste"),
            ("Vollbild", "F"),
        ];
        let spacing = u.row * 0.54;
        let height = m * 5. + spacing * rows.len() as f32;
        let panel = rect(m, bottom - height, u.width * 0.85, height);
        self.card(panel);
        let x = panel.left() + m;
        let y = panel.top() + m;
        let z = panel.right() - m;
        self.left(x, y + 3., 15., "Morgenspitze", SUN);
        self.right(
            z,
            y + 3.,
            12.,
            concat!("vCity  ", env!("CARGO_PKG_VERSION")),
            MUTED,
        );
        self.left(x, y + 26., 14., "Bring bis 08:00 möglichst viele", WHITE);
        self.left(x, y + 44., 14., "Menschen ans Ziel.", WHITE);
        for (i, (name, shortcut)) in rows.into_iter().enumerate() {
            let at = y + 72. + i as f32 * spacing;
            self.left(x, at, u.unit, name, MUTED);
            self.right(z, at, u.unit, shortcut, WHITE);
        }
    }
    fn live(&mut self, s: &Session) {
        let u = self.ui;
        let (m, g, b, h, w) = (u.margin, u.gap, u.button, u.top, u.width * 0.85);
        let game = &s.game;
        let sim = &game.sim;
        let stats = sim.stats();
        let y = m + h + g;
        let hh = if s.pinned { h * 2.68 } else { h };
        self.card(rect(m, y, w, hh));
        let x = m + m;
        let right = m + w - m;
        let title = y + h / 2.;
        self.fill(rect(x, title - b * 0.32, b, b * 0.64), 7., SKY);
        self.text(
            pos2(x + b / 2., title),
            Align2::CENTER_CENTER,
            16.,
            "42",
            INK,
        );
        self.left(x + b + g, title, 16., "Altstadt", WHITE);
        let pin = Rect::from_center_size(pos2(right - g, title), egui::Vec2::splat(b * 0.82));
        self.btn(pin, if s.pinned { "−" } else { "+" }, Pin, MUTED, SOFT);
        if !s.pinned {
            return;
        }
        self.left(x, y + h + g, 14., "Halt im Stau", MUTED);
        self.right(
            right,
            y + h + g,
            16.,
            format!("{} s", sim.bus_delay() as u32),
            if sim.bus_delay() > 0. { SUN } else { MINT },
        );
        self.left(x, y + h + g + u.row * 0.6, 14., "Wartende im Bus", MUTED);
        self.right(
            right,
            y + h + g + u.row * 0.6,
            16.,
            stats.bus_waiting,
            WHITE,
        );
        let t = y + hh - m - g * 0.4;
        let l = sim.lights();
        let phase = if l.left {
            "Linksabbieger"
        } else if l.cross {
            "Querverkehr"
        } else if l.straight {
            "Geradeaus"
        } else {
            "Räumzeit"
        };
        self.p.circle_filled(
            pos2(x + 5., t),
            5.,
            if l.left || l.cross || l.straight {
                MINT
            } else {
                RED
            },
        );
        self.left(x + m, t, 14., phase, WHITE);
        self.right(right, t, 14., format!("{} s", l.remaining.ceil()), MUTED);
    }
    fn panel(&mut self, s: &Session, size: Vec2) {
        let u = self.ui;
        let (m, g, b, h, w, row) = (u.margin, u.gap, u.button, u.top, u.width, u.row);
        let x = size.x - m - w;
        let game = &s.game;
        let sim = &game.sim;
        let plan = game.draft;
        let limits = sim.limits();
        let delta = plan != sim.plan();
        let tall = row * 10.8;
        let base = size.y - m;
        if !s.panel {
            let tab = rect(x, base - h, w, h);
            self.card(tab);
            self.btn(
                tab.shrink(5.),
                "Kreuzung bearbeiten",
                Panel,
                SUN,
                Color::TRANSPARENT,
            );
            return;
        }
        let top = base - tall;
        self.card(rect(x, top, w, tall));
        let a = x + m;
        let z = x + w - m;
        let t = top + m;
        self.left(a, t + g * 0.4, 11., "ALTSTADTBRÜCKE    /    SÜD", SUN);
        self.left(a, t + g * 3., 22., "Linksabbieger", WHITE);
        self.btn(rect(z - b, t, b, b), "×", Panel, MUTED, CARD);
        let lane_busy = sim.works() != Works::None;
        let values = [
            (
                "Grünzeit",
                format!("{} s", plan.green),
                Green(-1),
                Green(1),
                plan.green > limits.min_green,
                plan.green < limits.max_green,
            ),
            (
                "Spurlänge",
                format!("{} m", plan.lane),
                Lane(-1),
                Lane(1),
                !lane_busy && plan.lane > sim.plan().lane,
                !lane_busy && plan.lane < limits.max_lane,
            ),
        ];
        for (i, (label, value, less, more, lo, hi)) in values.into_iter().enumerate() {
            let y = top + row * (2.08 + i as f32 * 1.35);
            self.left(a, y, 16., label, WHITE);
            let tint = if i == 0 { MINT } else { SUN };
            let on = |enabled| {
                if enabled {
                    WHITE
                } else {
                    Color::from_rgb(99, 118, 131)
                }
            };
            self.btn(
                rect(z - b * 3.82, y - b / 2., b, b),
                "−",
                if lo { less } else { Block },
                on(lo),
                SOFT,
            );
            self.text(
                pos2(z - b * 1.91, y),
                Align2::CENTER_CENTER,
                18.,
                value,
                tint,
            );
            self.btn(
                rect(z - b, y - b / 2., b, b),
                "+",
                if hi { more } else { Block },
                on(hi),
                SOFT,
            );
        }
        let y = top + row * 4.29;
        self.left(a, y, 14., "Grün im Querverkehr", MUTED);
        self.right(z, y, 15., format!("{} s", sim.cross_green(plan)), WHITE);
        self.bar(
            rect(a, y + g * 1.5, z - a, g * 0.47),
            plan.green as f32 / (plan.green + sim.cross_green(plan)) as f32,
            MINT,
        );
        let y = top + row * 5.35;
        self.left(a, y, 16., "Am Ziel um 08:00", WHITE);
        self.right(
            z,
            y,
            12.,
            if delta { "VORSCHAU" } else { "PROGNOSE" },
            if delta { SUN } else { MUTED },
        );
        let y = y + g * 2.6;
        self.left(a, y, 12., "Personen", MUTED);
        self.right(
            z - b * 1.5,
            y,
            12.,
            if delta { "Bisher" } else { "Ohne Eingriff" },
            MUTED,
        );
        self.right(z, y, 12., if delta { "Neu" } else { "Aktuell" }, MUTED);
        if let Some(pred) = game.projection {
            let before = if delta { pred.without } else { game.baseline };
            let after = pred.with;
            for (i, (name, old, new)) in [
                ("Gesamt", before.arrived, after.arrived),
                ("Linie 42", before.bus_arrived, after.bus_arrived),
                ("Querverkehr", before.cross_arrived, after.cross_arrived),
            ]
            .into_iter()
            .enumerate()
            {
                let at = y + row * 0.61 * (i as f32 + 1.);
                self.left(a, at, 15., name, if i == 1 { SKY } else { WHITE });
                self.right(z - b * 1.5, at, 15., old, MUTED);
                self.right(
                    z,
                    at,
                    16.,
                    new,
                    if new > old {
                        MINT
                    } else if new < old {
                        RED
                    } else {
                        WHITE
                    },
                );
            }
            self.left(
                a,
                top + row * 8.26,
                12.,
                format!("Berechnet ab {}", time(pred.start)),
                MUTED,
            );
        } else {
            self.left(a, y + row, 14., "Verkehr wird berechnet …", MUTED);
        }
        let footer = top + row * 9.04;
        let note = match sim.works() {
            Works::Clearing => "Zufahrt wird geräumt".to_string(),
            Works::Marking(rem) => format!("Markierung · noch {} s", rem.ceil()),
            Works::None if sim.active().green != sim.plan().green => {
                format!("Neue Schaltung in {} s", sim.next_cycle().ceil())
            }
            _ if delta && plan.lane > sim.plan().lane => {
                format!("Markierung · {} s", limits.marking_seconds)
            }
            _ if delta => "Nächster Umlauf".to_string(),
            _ if game.message.is_empty() => "Keine Änderung".to_string(),
            _ => game.message.clone(),
        };
        self.left(a, footer, 14., note, MUTED);
        self.right(
            z,
            footer,
            15.,
            money(sim.cost(plan).unwrap_or_default()),
            WHITE,
        );
        let y = base - m - b;
        if delta {
            self.btn(rect(a, y, b, b), "×", Revert, WHITE, SOFT);
            self.btn(
                rect(a + b + g, y, z - a - b - g, b),
                "Änderung übernehmen",
                Accept,
                INK,
                SUN,
            );
        } else {
            self.btn(
                rect(a, y, z - a, b),
                "Änderung übernehmen",
                Block,
                MUTED,
                SOFT,
            );
        }
    }
    fn results(&mut self, s: &Session, size: Vec2) {
        let u = self.ui;
        let (w, h) = (u.width * 1.54, u.row * 8.15);
        let card = Rect::from_center_size(pos2(size.x / 2., size.y / 2.), vec2(w, h));
        self.card(card);
        let [a, z] = [card.left() + u.margin * 1.6, card.right() - u.margin * 1.6];
        let y = card.top() + u.row * 0.7;
        self.left(a, y, 13., "ALTSTADTBRÜCKE    /    08:00", SUN);
        let (old, new) = (s.game.baseline, s.game.sim.stats());
        self.left(
            a,
            y + u.row * 0.81,
            25.,
            format!("{} Menschen am Ziel", new.arrived),
            WHITE,
        );
        let delta = new.arrived as i32 - old.arrived as i32;
        self.left(
            a,
            y + u.row * 1.53,
            16.,
            format!("{delta:+} gegenüber dem Morgen ohne Eingriff"),
            if delta >= 0 { MINT } else { RED },
        );
        let rows = [
            ("Mit Linie 42 am Ziel", new.bus_arrived, old.bus_arrived),
            (
                "Im Querverkehr am Ziel",
                new.cross_arrived,
                old.cross_arrived,
            ),
            (
                "Noch auf dem Weg",
                new.traveling - new.waiting,
                old.traveling - old.waiting,
            ),
            ("Wartend", new.waiting, old.waiting),
        ];
        for (i, (label, value, base)) in rows.into_iter().enumerate() {
            let t = y + u.row * (2.6 + i as f32 * 0.78);
            self.left(a, t, 16., label, MUTED);
            self.right(
                z,
                t,
                16.,
                format!("{}    ({:+})", value, value as i32 - base as i32),
                WHITE,
            );
        }
        self.btn(
            rect(a, card.bottom() - u.row * 1.54, z - a, u.row),
            "Morgen erneut spielen",
            Restart,
            INK,
            SUN,
        );
    }
}
pub fn paint(ctx: &Context, s: &Session, size: Vec2, cursor: Vec2) -> Hits {
    let mut hud = Hud {
        p: ctx.layer_painter(egui::LayerId::background()),
        hover: pos2(cursor.x, cursor.y),
        hits: Hits::default(),
        ui: &s.view.ui,
    };
    hud.map(s, size);
    hud.clock(s, size);
    hud.live(s);
    hud.tools(s, size);
    if s.game.sim.finished() {
        hud.results(s, size)
    } else {
        hud.panel(s, size)
    }
    hud.hits
}
#[cfg(test)]
mod tests {
    use super::*;
    fn morning() -> Session {
        Session::new(
            vcity::view::View::parse(include_str!("../assets/bridge.json")).unwrap(),
            vcity_sim::Sim::new(include_str!("../assets/traffic.json")).unwrap(),
        )
    }

    fn check_targets(s: &Session, size: Vec2, actions: &[Action]) {
        let ctx = Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(size.x, size.y));
        let mut output = ctx.run_pass(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let hits = paint(ctx, s, size, Vec2::ZERO);
                for &action in actions {
                    let &(r, _) = hits
                        .0
                        .iter()
                        .find(|(_, id)| *id == action)
                        .unwrap_or_else(|| panic!("missing {action:?}"));
                    assert!(screen.contains_rect(r), "{action:?}");
                    for y in [r.top() + 1., r.center().y, r.bottom() - 1.] {
                        assert_eq!(
                            hits.at(Vec2::new(r.center().x, y)),
                            Some(action),
                            "{action:?} at {r:?} for {size}"
                        );
                    }
                }
            },
        );
        output.textures_delta.clear();
        ctx.fonts_mut(|fonts| {
            for clipped in &output.shapes {
                if let egui::Shape::Text(label) = &clipped.shape {
                    let text = label.galley.text();
                    assert!(
                        fonts.has_glyphs(&FontId::proportional(s.view.ui.unit), text),
                        "Missing glyph in {text}"
                    );
                }
            }
        });
    }

    #[test]
    fn both_tools_and_live_lane_handle_remain_reachable() {
        let s = morning();
        for size in [
            Vec2::from(s.view.ui.window),
            Vec2::new(MIN_WIDTH, MIN_HEIGHT),
        ] {
            check_targets(&s, size, &[Green(1), Lane(1), Play, Above, DragLane]);
        }
    }

    #[test]
    fn help_keeps_the_clock_and_editor_live() {
        let mut s = morning();
        let size = Vec2::new(MIN_WIDTH, MIN_HEIGHT);
        check_targets(&s, size, &[Help]);
        s.command(Help);
        s.command(Green(1));
        s.advance(0.1);
        assert!(s.help && s.game.sim.seconds() > 0.);
        check_targets(&s, size, &[Help, Play, Green(1), Accept]);
        s.command(Help);
        assert!(!s.help);
        assert_eq!(s.game.draft.green, s.game.sim.plan().green + 1);
    }

    #[test]
    fn longest_lane_handle_clears_toolbar_in_both_views() {
        let mut s = morning();
        s.command(Lane(4));
        let size = Vec2::new(MIN_WIDTH, MIN_HEIGHT);
        check_targets(&s, size, &[DragLane, Accept]);
        s.command(Above);
        s.advance(1.);
        check_targets(&s, size, &[DragLane, Accept]);
    }
}
