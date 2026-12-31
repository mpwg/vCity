// SPDX-License-Identifier: AGPL-3.0-or-later
//! Static scenery in metres, with Y up and north along negative Z.

use serde::Deserialize;
use std::collections::BTreeMap;

mod houses;

type Point = [f32; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Box,
    Sphere,
    Cylinder,
    Roof,
    Pyramid,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub kind: Kind,
    pub center: Point,
    pub size: Point,
    pub yaw: f32,
    pub color: u32,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(try_from = "String")]
struct Paint(u32);

impl TryFrom<String> for Paint {
    type Error = String;

    fn try_from(value: String) -> Result<Self, String> {
        if value.len() == 6
            && !value.starts_with('+')
            && let Ok(rgb) = u32::from_str_radix(&value, 16)
        {
            return Ok(Self(rgb));
        }
        Err(format!("invalid RGB paint '{value}'"))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct City {
    version: u16,
    units: String,
    seed: u32,
    world: World,
    models: BTreeMap<String, Vec<Shape>>,
    sites: BTreeMap<String, Vec<Site>>,
    rows: Vec<Row>,
    architecture: houses::Architecture,
    blocks: Vec<houses::Block>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct World {
    extent: [f32; 2],
    ground: f32,
    soil: Paint,
    thickness: f32,
    street_limits: [f32; 2],
    river: River,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct River {
    north: f32,
    south: f32,
    level: f32,
    water: Paint,
    ripples: u16,
    length: [f32; 2],
    width: [f32; 2],
    skin: f32,
    tones: Vec<Paint>,
}

/// A local stream keeps a fixed plan reproducible, including on mobile.
struct Seed(u32);

impl Seed {
    fn sample(&mut self, [start, end]: [f32; 2]) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        start + (self.0 >> 8) as f32 * (end - start) / (1 << 24) as f32
    }
}

impl World {
    fn terrain(&self, out: &mut Vec<Part>, mut seed: Seed) -> Result<(), String> {
        let [x, z] = self.extent;
        let [x_limit, z_limit] = self.street_limits;
        let r = &self.river;
        if !(x > x_limit
            && (2. * x).is_finite()
            && (2. * z).is_finite()
            && z > z_limit
            && x_limit > 0.
            && z_limit > 0.
            && self.thickness > 0.
            && (self.ground - self.thickness).is_finite())
        {
            return Err("invalid world dimensions".into());
        }
        if !(-z < r.north
            && r.north < r.south
            && r.south < -z_limit
            && r.level < self.ground
            && r.level > self.ground - self.thickness
            && r.skin > 0.
            && r.skin.is_finite()
            && !r.tones.is_empty()
            && r.length[0] > 0.
            && r.length[0] <= r.length[1]
            && r.length[1] < x * 2.
            && r.width[0] > 0.
            && r.width[0] <= r.width[1]
            && r.width[1] < r.south - r.north)
        {
            return Err("invalid world.river bounds or surface".into());
        }

        for (start, end, top, paint) in [
            (-z, r.north, self.ground, self.soil),
            (r.north, r.south, r.level, r.water),
            (r.south, z, self.ground, self.soil),
        ] {
            out.push(Part {
                kind: Kind::Box,
                center: [0., top - self.thickness / 2., (start + end) / 2.],
                size: [x * 2., self.thickness, end - start],
                color: paint.0,
                yaw: 0.,
            });
        }
        for i in 0..r.ripples {
            let w = seed.sample(r.length);
            let d = seed.sample(r.width);
            out.push(Part {
                kind: Kind::Box,
                center: [
                    seed.sample([-x + w / 2., x - w / 2.]),
                    r.level,
                    seed.sample([r.north + d / 2., r.south - d / 2.]),
                ],
                size: [w, r.skin, d],
                color: r.tones[usize::from(i) % r.tones.len()].0,
                yaw: 0.,
            });
        }
        Ok(())
    }
}

// Tuple shapes keep the repeated model data compact. Angles in the file
// are degrees, spacing is measured in world metres along local +X.
#[derive(Deserialize)]
struct Shape(Kind, Point, Point, Paint);
#[derive(Deserialize)]
struct Site(Point, f32, f32);
#[derive(Deserialize)]
struct Row(String, Point, f32, f32, u16, f32);

#[derive(Clone, Copy)]
struct Frame {
    origin: Point,
    yaw: f32,
}

impl Frame {
    fn at(self, [x, y, z]: Point) -> Self {
        let [a, b, c] = self.origin;
        let (s, t) = self.yaw.sin_cos();
        Self {
            origin: [a + x * t + z * s, b + y, c - x * s + z * t],
            ..self
        }
    }

    fn emit(self, out: &mut Vec<Part>, kind: Kind, size: Point, paint: Paint) {
        out.push(Part {
            kind,
            center: self.origin,
            size,
            yaw: self.yaw,
            color: paint.0,
        });
    }
}

impl City {
    fn place(
        &self,
        out: &mut Vec<Part>,
        frame: Frame,
        name: &str,
        scale: f32,
    ) -> Result<(), String> {
        let shapes = self
            .models
            .get(name)
            .ok_or_else(|| format!("unknown model '{name}'"))?;
        if !frame.yaw.is_finite() || !(scale > 0. && scale.is_finite()) {
            return Err(format!("invalid orientation or scale of '{name}'"));
        }
        let [x, z] = self.world.extent;
        for &Shape(kind, center, size, paint) in shapes {
            let at = frame.at(center.map(|v| v * scale));
            let scaled = size.map(|v| v * scale);
            if !(at.origin[0].abs() <= x
                && at.origin[2].abs() <= z
                && at.origin[1].is_finite()
                && scaled.iter().all(|v| v.is_finite() && *v > 0.))
            {
                return Err(format!("invalid placement of '{name}' at {:?}", at.origin));
            }
            at.emit(out, kind, scaled, paint);
        }
        Ok(())
    }

    fn landmarks(&self, out: &mut Vec<Part>) -> Result<(), String> {
        for (name, shapes) in &self.models {
            if shapes.is_empty()
                || shapes.iter().any(|Shape(_, center, size, _)| {
                    center.iter().any(|v| !v.is_finite())
                        || size.iter().any(|v| !v.is_finite() || *v <= 0.)
                })
            {
                return Err(format!("invalid model '{name}'"));
            }
        }
        for (name, instances) in &self.sites {
            for &Site(origin, angle, scale) in instances {
                let frame = Frame {
                    origin,
                    yaw: angle.to_radians(),
                };
                self.place(out, frame, name, scale)?;
            }
        }
        for Row(name, origin, angle, scale, count, spacing) in &self.rows {
            if *count == 0 || !spacing.is_finite() || *spacing <= 0. {
                return Err(format!("invalid spacing or count for row '{name}'"));
            }
            let frame = Frame {
                origin: *origin,
                yaw: angle.to_radians(),
            };
            for i in 0..*count {
                let at = frame.at([f32::from(i) * spacing, 0., 0.]);
                self.place(out, at, name, *scale)?;
            }
        }
        Ok(())
    }

    fn parts(&self) -> Result<Vec<Part>, String> {
        if self.version != 1 {
            return Err(format!("unsupported version {}", self.version));
        }
        if self.units != "m" {
            return Err(format!("unsupported units '{}'", self.units));
        }
        let mut out = Vec::new();
        self.world.terrain(&mut out, Seed(self.seed))?;
        self.landmarks(&mut out)?;
        self.houses(&mut out)?;
        Ok(out)
    }
}

/// Expand a packaged scene once, before uploading the static instance buffer.
pub fn build(json: &str) -> Result<Vec<Part>, String> {
    serde_json::from_str::<City>(json)
        .map_err(|error| error.to_string())
        .and_then(|city| city.parts())
        .map_err(|error| format!("city.json: {error}"))
}

#[cfg(test)]
mod tests;
