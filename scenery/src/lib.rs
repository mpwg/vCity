// SPDX-License-Identifier: AGPL-3.0-or-later
//! Static scenery in metres, with Y up and north along negative Z.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

use serde::Deserialize;

type Point = [f32; 3];

#[derive(Clone, Copy, Deserialize)]
#[serde(try_from = "String")]
struct Paint(u32);

impl TryFrom<String> for Paint {
    type Error = String;

    fn try_from(value: String) -> Result<Self, String> {
        if value.len() == 6 && value.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Ok(Self(u32::from_str_radix(&value, 16).unwrap()));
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
            && z > z_limit
            && x_limit > 0.
            && z_limit > 0.
            && self.thickness > 0.
            && self.ground.is_finite())
        {
            return Err("invalid world dimensions".into());
        }
        if !(-z < r.north
            && r.north < r.south
            && r.south < -z_limit
            && r.level < self.ground
            && r.level > self.ground - self.thickness
            && r.skin > 0.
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

impl City {
    fn parts(&self) -> Result<Vec<Part>, String> {
        if self.version != 1 {
            return Err(format!("unsupported version {}", self.version));
        }
        if self.units != "m" {
            return Err(format!("unsupported units '{}'", self.units));
        }
        let mut out = Vec::new();
        self.world.terrain(&mut out, Seed(self.seed))?;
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
