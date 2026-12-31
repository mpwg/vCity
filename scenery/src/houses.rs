// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;
use std::f32::consts::{FRAC_PI_2, PI};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Architecture {
    floor: f32,
    retail: f32,
    bay: f32,
    gap: f32,
    cornice: f32,
    ledge: f32,
    eaves: f32,
    base: f32,
    hip: f32,
    dormer_inset: f32,
    chimney_offset: [f32; 2],
    window: String,
    plain_window: String,
    rear_window: String,
    balcony: String,
    dormer: String,
    chimney: String,
    entrance: String,
    shop: String,
    corner: String,
    styles: BTreeMap<String, Style>,
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Detail {
    Full,
    Town,
    Far,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Roof {
    Gable,
    Hip,
    Flat,
}

// Wall, rustication, trim, tile, upper floors, roof type, rise and awning model.
#[derive(Deserialize)]
struct Style(Paint, Paint, Paint, Paint, u8, Roof, f32, Option<String>);

// Start of the row at mid-depth, heading, frontage, depth, house count,
// detail and repeating list of styles. The front faces local +Z.
#[derive(Deserialize)]
pub(super) struct Block(Point, f32, f32, f32, u8, Detail, Vec<String>);

struct House<'a> {
    city: &'a City,
    frame: Frame,
    width: f32,
    depth: f32,
    style: &'a Style,
    detail: Detail,
}

impl City {
    pub(super) fn houses(&self, out: &mut Vec<Part>) -> Result<(), String> {
        let a = &self.architecture;
        if ![
            a.floor,
            a.retail,
            a.bay,
            a.gap,
            a.cornice,
            a.ledge,
            a.eaves,
            a.base,
            a.dormer_inset,
        ]
        .iter()
        .all(|v| v.is_finite() && *v > 0.)
            || !(0. < a.hip && a.hip < 1.)
        {
            return Err("invalid architecture bay or trim dimensions".into());
        }
        let [x, z] = self.world.extent;
        let [road_x, road_z] = self.world.street_limits;
        let river = &self.world.river;
        for (index, Block(origin, angle, length, depth, count, detail, styles)) in
            self.blocks.iter().enumerate()
        {
            let frame = Frame {
                origin: *origin,
                yaw: angle.to_radians(),
            };
            let pitch = length / f32::from(*count);
            let width = pitch - a.gap;
            if styles.is_empty()
                || *count == 0
                || !frame.yaw.is_finite()
                || ![width, *depth]
                    .iter()
                    .all(|v| (a.bay..=a.bay * 32.).contains(v))
            {
                return Err(format!("invalid dimensions or styles in block {index}"));
            }
            let palette = styles
                .iter()
                .map(|name| {
                    let style = a
                        .styles
                        .get(name)
                        .ok_or_else(|| format!("unknown style '{name}' in block {index}"))?;
                    if style.4 == 0 || style.4 > 32 || !style.6.is_finite() || style.6 <= 0. {
                        return Err(format!("invalid height for '{name}' in block {index}"));
                    }
                    Ok(style)
                })
                .collect::<Result<Vec<_>, String>>()?;
            let start = out.len();
            for i in 0..*count {
                let style = palette[usize::from(i) % palette.len()];
                let house = House {
                    city: self,
                    frame: frame.at([(f32::from(i) + 0.5) * pitch, 0., 0.]),
                    width,
                    depth: *depth,
                    style,
                    detail: *detail,
                };
                house.draw(out, i == 0, i + 1 == *count)?;
            }
            for p in &out[start..] {
                let [cx, cy, cz] = p.center;
                let [w, h, d] = p.size;
                let (s, c) = p.yaw.sin_cos();
                let dx = (c.abs() * w + s.abs() * d) / 2.;
                let dz = (s.abs() * w + c.abs() * d) / 2.;
                if cx.abs() - dx < road_x || cz.abs() - dz < road_z {
                    return Err(format!(
                        "block {index} intrudes on street at {:?}",
                        p.center
                    ));
                }
                if !(cx.abs() + dx <= x
                    && cz.abs() + dz <= z
                    && cy.is_finite()
                    && h.is_finite()
                    && (cz + dz <= river.north || cz - dz >= river.south))
                {
                    return Err(format!("block {index} outside land at {:?}", p.center));
                }
            }
        }
        Ok(())
    }
}

impl House<'_> {
    fn draw(&self, out: &mut Vec<Part>, left: bool, right: bool) -> Result<(), String> {
        let a = &self.city.architecture;
        let Style(wall, stone, trim, _, floors, _, _, _) = *self.style;
        let top = a.retail + a.floor * f32::from(floors);
        let w = self.width;
        let d = self.depth;
        let course = |out: &mut Vec<Part>, y, h, lip: f32, paint| {
            self.frame.at([0., y, 0.]).emit(
                out,
                Kind::Box,
                [w + lip.min(a.gap), h, d + lip],
                paint,
            );
        };
        course(out, a.retail / 2., a.retail, 0., stone);
        course(out, (a.retail + top) / 2., top - a.retail, 0., wall);
        course(out, a.retail, a.cornice, a.eaves, trim);
        course(out, top, a.cornice, a.eaves, trim);
        if self.detail != Detail::Far {
            course(out, a.base / 2., a.base, a.ledge, trim);
            course(out, top - a.cornice, a.ledge, a.ledge, stone);
        }
        if self.detail == Detail::Full {
            for i in 1..floors {
                course(
                    out,
                    a.retail + a.floor * f32::from(i),
                    a.ledge,
                    a.ledge,
                    trim,
                );
            }
        }
        self.facade(out, 0., w, d, true)?;
        if self.detail != Detail::Far {
            self.facade(out, PI, w, d, false)?;
        }
        if left {
            self.facade(out, -FRAC_PI_2, d, w, false)?;
        }
        if right {
            self.facade(out, FRAC_PI_2, d, w, false)?;
        }
        self.roof(out, top + a.cornice / 2.)
    }

    fn facade(
        &self,
        out: &mut Vec<Part>,
        angle: f32,
        width: f32,
        depth: f32,
        front: bool,
    ) -> Result<(), String> {
        let a = &self.city.architecture;
        let side = Frame {
            yaw: self.frame.yaw + angle,
            ..self.frame
        }
        .at([0., 0., depth / 2.]);
        let bays = (width / a.bay).round() as u8;
        let pitch = width / f32::from(bays);
        let decorate = self.detail == Detail::Full && front;
        let shopfront = front && self.detail != Detail::Far;
        let window = if decorate {
            &a.window
        } else if self.detail == Detail::Full || (self.detail == Detail::Town && front) {
            &a.plain_window
        } else {
            &a.rear_window
        };
        let place = |out: &mut Vec<Part>, f, name: &str| self.city.place(out, f, name, 1.);
        for i in 0..bays {
            let at = side.at([(f32::from(i) + 0.5) * pitch - width / 2., 0., 0.]);
            let main = i == bays / 2;
            if shopfront {
                if main {
                    place(out, at, &a.entrance)?;
                } else {
                    place(out, at, &a.shop)?;
                    if let Some(awning) = &self.style.7 {
                        place(out, at, awning)?;
                    }
                }
            } else {
                place(out, at.at([0., a.retail / 2., 0.]), window)?;
            }
            for j in 0..self.style.4 {
                let base = a.retail + a.floor * f32::from(j);
                place(out, at.at([0., base + a.floor / 2., 0.]), window)?;
                if decorate && main && j == 0 {
                    place(out, at.at([0., base, 0.]), &a.balcony)?;
                }
            }
        }
        if decorate {
            for sign in [-1., 1.] {
                for j in 0..self.style.4 {
                    let center = a.retail + a.floor * (f32::from(j) + 0.5);
                    place(
                        out,
                        side.at([sign * (width / 2. - a.cornice), center, 0.]),
                        &a.corner,
                    )?;
                }
            }
        }
        Ok(())
    }

    fn roof(&self, out: &mut Vec<Part>, top: f32) -> Result<(), String> {
        let a = &self.city.architecture;
        let Style(_, _, trim, tile, _, shape, rise, _) = *self.style;
        let roof = self.frame.at([0., top, 0.]);
        let w = self.width + a.gap;
        let d = self.depth + 2. * a.eaves;
        let mid = roof.at([0., rise / 2., 0.]);
        let hip = if matches!(shape, Roof::Hip) {
            w * a.hip
        } else {
            0.
        };
        if matches!(shape, Roof::Flat) {
            mid.emit(out, Kind::Box, [w, rise, d], tile);
            for sign in [-1., 1.] {
                roof.at([0., rise, sign * (d - a.ledge) / 2.]).emit(
                    out,
                    Kind::Box,
                    [w, a.cornice, a.ledge],
                    trim,
                );
            }
        } else {
            // Each end pyramid meets the shortened gable at its ridge.
            mid.emit(out, Kind::Roof, [w - hip, rise, d], tile);
            if hip > 0. {
                for sign in [-1., 1.] {
                    mid.at([sign * (w - hip) / 2., 0., 0.]).emit(
                        out,
                        Kind::Pyramid,
                        [hip, rise, d],
                        tile,
                    );
                }
            }
            if self.detail != Detail::Far {
                let n = ((w - hip) / (a.bay * 1.5)).round().max(1.) as u8;
                for i in 0..n {
                    let x = ((f32::from(i) + 0.5) / f32::from(n) - 0.5) * (w - hip);
                    self.city.place(
                        out,
                        roof.at([x, 0., d / 2. - a.dormer_inset]),
                        &a.dormer,
                        1.,
                    )?;
                }
            }
        }
        let [x, z] = a.chimney_offset;
        self.city
            .place(out, roof.at([w * x, rise, -d * z]), &a.chimney, 1.)
    }
}
