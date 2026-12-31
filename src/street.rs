// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::view::Road;
use glam::{Vec2, Vec3};
use vcity_scenery::{Kind, Part};
use vcity_sim::{Route, Sim, Vehicle, Works};

use serde::Deserialize;
use std::f32::consts::{FRAC_PI_2, PI};

fn color(s: &str) -> u32 {
    u32::from_str_radix(s, 16).expect("validated color")
}
fn block(center: [f32; 3], size: [f32; 3], color: u32) -> Part {
    Part {
        kind: Kind::Box,
        center,
        size,
        yaw: 0.,
        color,
    }
}
pub fn pose(r: &Road, v: &Vehicle) -> (Vec2, f32) {
    let d = v.distance + v.length * 0.5;
    let x = r.through_x;
    match v.route {
        Route::Straight => (Vec2::new(x, r.halt_z + d), 0.),
        Route::NorthSouth => (Vec2::new(-x, -r.halt_z - d), PI),
        Route::EastWest => (Vec2::new(r.halt_x + d, -r.cross_z), FRAC_PI_2),
        Route::WestEast => (Vec2::new(-r.halt_x - d, r.cross_z), -FRAC_PI_2),
        Route::Left if d > 0. => {
            let f = v.turn_fraction;
            (
                Vec2::new(x + (r.turn_x - x) * f, r.halt_z + d),
                ((x - r.turn_x) / r.taper * 6. * f * (1. - f)).atan(),
            )
        }
        Route::Left => {
            let radius = r.halt_z + r.cross_z;
            let turn = (-d / radius).min(FRAC_PI_2);
            let extra = (-d - FRAC_PI_2 * radius).max(0.);
            (
                Vec2::new(
                    r.turn_x - radius * (1. - turn.cos()) - extra,
                    r.halt_z - radius * turn.sin(),
                ),
                turn,
            )
        }
    }
}

#[derive(Deserialize)]
struct Piece([f32; 3], [f32; 3], String);
#[derive(Deserialize)]
pub struct Fleet {
    version: u32,
    palette: Vec<String>,
    car: Vec<Piece>,
    bus: Vec<Piece>,
}
impl Fleet {
    pub fn parse(json: &str) -> Result<Self, String> {
        let models: Self =
            serde_json::from_str(json).map_err(|e| format!("vehicles.json · {e}"))?;
        let valid = |s: &String| s.len() == 6 && u32::from_str_radix(s, 16).is_ok();
        if models.version != 1
            || models.palette.is_empty()
            || !models.palette.iter().all(valid)
            || [&models.bus, &models.car].iter().any(|parts| {
                parts.is_empty()
                    || parts
                        .iter()
                        .any(|p| p.1.iter().any(|v| *v <= 0.) || p.2 != "body" && !valid(&p.2))
            })
        {
            return Err("vehicles.json · Fahrzeugmodell, Maße oder Farbe ungültig".into());
        }
        Ok(models)
    }
    pub fn moving(&self, r: &Road, s: &Sim, alpha: f32) -> Vec<Part> {
        let mut parts = Vec::new();
        for vehicle in s.vehicles() {
            let mut v = *vehicle;
            if v.distance > r.extent - r.halt_z - v.length {
                continue;
            }
            // Interpolate the short interval between two simulation steps.
            v.distance += v.speed * vcity_sim::DT * (1. - alpha);
            let (p, yaw) = pose(r, &v);
            let (sin, cos) = yaw.sin_cos();
            let body = color(&self.palette[v.id as usize % self.palette.len()]);
            for Piece([dx, y, dz], size, material) in if v.bus { &self.bus } else { &self.car } {
                let z = dz * v.length;
                let pos = [p.x + cos * dx + sin * z, *y, p.y - sin * dx + cos * z];
                let tint = if material == "body" {
                    body
                } else {
                    color(material)
                };
                let mut piece = block(pos, [size[0], size[1], size[2] * v.length], tint);
                piece.yaw = yaw;
                parts.push(piece);
            }
        }
        let lights = s.lights();
        let w = r.north_south_width / 2.;
        let h = r.east_west_width / 2.;
        for (x, z, green) in [
            (r.turn_x, r.halt_z, lights.left),
            (w, r.halt_z, lights.straight),
            (-w, -r.halt_z, lights.straight),
            (r.halt_x, -h, lights.cross),
            (-r.halt_x, h, lights.cross),
        ] {
            let left = x == r.turn_x;
            let dims = r.crosswalk / 2.;
            let head = Vec3::new(x, if left { dims * 3.6 } else { dims * 2.35 }, z);
            let lamp = head + Vec3::Y * if green { -dims * 0.22 } else { dims * 0.22 };
            parts.push(block(
                head.to_array(),
                [dims * 0.42, dims, dims * 0.42],
                0x212933,
            ));
            let mut l = block(
                lamp.to_array(),
                [dims * 0.57, dims * 0.39, dims * 0.57],
                if green { 0x41ff98 } else { 0xff483a },
            );
            l.kind = Kind::Cylinder;
            parts.push(l);
        }
        lane(&mut parts, r, s.active().lane as f32, s.works());
        parts
    }
}
fn line(v: &mut Vec<Part>, a: Vec2, b: Vec2, width: f32, col: u32) {
    let d = b - a;
    if d.length_squared() < 1e-6 {
        return;
    }
    let c = (a + b) * 0.5;
    let mut m = block(
        [c.x, width * 0.025, c.y],
        [width, width * 0.05, d.length()],
        col,
    );
    m.yaw = d.x.atan2(d.y);
    v.push(m);
}
fn lane(v: &mut Vec<Part>, r: &Road, len: f32, works: Works) {
    let t = r.stripe_interval;
    let lw = t / 32.;
    let dx = r.through_x / 2.;
    let paint = color(&r.line);
    let z = r.halt_z;
    let end = z + len;
    let mid = end - r.taper;
    let a = Vec2::new(dx, mid);
    let b = Vec2::new(-dx, end);
    line(v, Vec2::new(dx, z), a, lw, paint);
    line(v, a, b, lw, paint);
    let mut i = end;
    while i < r.extent {
        line(v, Vec2::new(-dx, i), Vec2::new(dx, i + t * 0.5), lw, paint);
        i += t * 0.6;
    }
    if matches!(works, Works::Marking(_)) {
        let start = Vec2::new(r.turn_x, z);
        line(v, start, Vec2::new(r.turn_x, end), lw * 14., 0xd38844);
        for i in 0..6 {
            v.push(block(
                [dx * (i as f32 - 1.) * 0.6, lw * 2., end],
                [lw * 2., lw * 4., lw * 2.],
                if i % 2 == 0 { 0xf74b24 } else { paint },
            ));
        }
    }
    // Turn arrow and straight ahead arrow painted inside each lane.
    for (x, turn) in [(r.turn_x, true), (r.through_x, false)] {
        let tip = Vec2::new(x, z + t);
        let point = if turn {
            tip - Vec2::X * t * 0.18
        } else {
            tip - Vec2::Y * t * 0.18
        };
        let axis = (point - tip).normalize();
        line(v, tip, tip + Vec2::Y * t * 0.42, lw * 1.6, paint);
        line(v, tip, point, lw * 1.6, paint);
        for sign in [-1., 1.] {
            line(
                v,
                point,
                point + (-axis + sign * axis.perp()) * t * 0.12,
                lw * 1.5,
                paint,
            );
        }
    }
}

pub fn roads(r: &Road) -> Vec<Part> {
    let mut v = vec![];
    let (w, h) = (r.north_south_width / 2., r.east_west_width / 2.);
    let (t, p, l) = (r.stripe_interval, r.pavement, r.extent);
    let (asphalt, curb, tile, post, paint) = (
        color(&r.asphalt),
        color(&r.curb),
        color(&r.paving),
        color(&r.post),
        color(&r.line),
    );
    let lw = t / 32.;
    v.push(block([0., -lw * 0.5, 0.], [2. * w, lw, 2. * l], asphalt));
    for ns in [true, false] {
        let (width, edge, halt) = if ns {
            (w, h, r.halt_z)
        } else {
            (h, w, r.halt_x)
        };
        for sign in [-1., 1.] {
            let origin = Vec2::ZERO;
            let along = if ns { Vec2::Y } else { Vec2::X } * sign;
            let right = Vec2::new(along.y, -along.x);
            let local = |x: f32, z: f32| origin + right * x + along * z;
            let rect = |x: f32, y: f32, z: f32, dx: f32, dy: f32, dz: f32, c: u32| {
                let a = local(x, z);
                let mut b = block([a.x, y, a.y], [dx, dy, dz], c);
                b.yaw = along.x.atan2(along.y);
                b
            };
            if !ns {
                v.push(rect(
                    0.,
                    -lw * 0.5,
                    (edge + l) * 0.5,
                    2. * width,
                    lw,
                    l - edge,
                    asphalt,
                ));
            }
            for side in [-1., 1.] {
                let begin = if ns { edge } else { edge + p };
                let center = (begin + l) * 0.5;
                v.push(rect(
                    side * (width + p * 0.5),
                    lw * 0.2,
                    center,
                    p,
                    lw,
                    l - begin,
                    tile,
                ));
                v.push(rect(
                    side * (width + lw * 0.5),
                    lw * 0.38,
                    center,
                    lw,
                    lw,
                    l - begin,
                    curb,
                ));
                line(
                    &mut v,
                    local(side * (width - lw * 2.), halt),
                    local(side * (width - lw * 2.), l),
                    lw * 0.7,
                    paint,
                );
            }
            if ns {
                for side in [-1., 1.] {
                    line(
                        &mut v,
                        local(side * r.through_x * 0.5, halt),
                        local(side * r.through_x * 0.5, l),
                        lw,
                        paint,
                    );
                }
            } else {
                let mut i = halt;
                while i < l {
                    line(&mut v, local(0., i), local(0., i + t / 2.), lw, paint);
                    i += t;
                }
            }
            let left = if ns && sign > 0. {
                -r.through_x / 2.
            } else if ns {
                r.through_x / 2.
            } else {
                0.
            };
            line(
                &mut v,
                local(left, halt),
                local(width, halt),
                lw * 2.,
                paint,
            );
            let mut strip = -width + lw * 3.;
            while strip < width {
                v.push(rect(
                    strip,
                    lw * 0.04,
                    edge + (halt - edge) * 0.52,
                    lw * 2.7,
                    lw * 0.08,
                    r.crosswalk,
                    paint,
                ));
                strip += lw * 5.3;
            }
            // Signal supports and repeated double-sided street lights.
            let pole_x = width + lw * 2.;
            let ht = r.crosswalk;
            v.push(rect(pole_x, ht * 0.6, halt, lw, ht * 1.2, lw, post));
            if ns && sign > 0. {
                v.push(rect(pole_x, ht, halt, lw, ht * 2., lw, post));
                v.push(rect(pole_x / 2., ht * 2., halt, pole_x, lw, lw, post));
            }
            let mut z = halt + t;
            while z < l {
                let height = ht * 2.55;
                v.push(rect(
                    pole_x,
                    height / 2.,
                    z,
                    lw * 0.76,
                    height,
                    lw * 0.76,
                    post,
                ));
                v.push(rect(width, height, z, p, lw * 0.64, lw * 0.72, post));
                v.push(rect(
                    width - p / 2.,
                    height,
                    z,
                    p * 0.46,
                    lw,
                    lw * 2.6,
                    0xece7cc,
                ));
                z += r.lamp_interval;
            }
        }
    }
    v
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn left_turn_is_continuous_and_exits_into_westbound_lane() {
        let r = crate::view::View::parse(include_str!("../assets/bridge.json"))
            .unwrap()
            .road;
        let s = Sim::new(include_str!("../assets/traffic.json")).unwrap();
        let mut v = *s.vehicles().find(|v| v.route == Route::Left).unwrap();
        v.distance = -v.length * 0.5;
        let mut pos = pose(&r, &v).0;
        assert!((pos.y - r.halt_z).abs() < 0.01);
        for _ in 0..400 {
            v.distance -= 0.1;
            let next = pose(&r, &v).0;
            assert!(pos.distance(next) < 0.15);
            pos = next;
        }
        assert!(pos.x < -r.halt_x);
        assert!((pos.y + r.cross_z).abs() < 0.01);
    }
}
