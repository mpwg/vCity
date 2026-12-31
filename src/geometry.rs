// SPDX-License-Identifier: AGPL-3.0-or-later
use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use vcity_scenery::{Kind, Part};

#[derive(Pod, Zeroable, Clone, Copy)]
#[repr(C)]
pub struct Vertex {
    pub xyz: [f32; 3],
    pub norm: [f32; 3],
}
#[derive(Pod, Zeroable, Copy, Clone)]
#[repr(C)]
pub struct Instance {
    pub center: [f32; 3],
    pub scale: [f32; 3],
    pub yaw: [f32; 2],
    pub tint: [u8; 4],
}
pub const KINDS: [Kind; 5] = [
    Kind::Box,
    Kind::Sphere,
    Kind::Cylinder,
    Kind::Roof,
    Kind::Pyramid,
];
impl From<&Part> for Instance {
    fn from(p: &Part) -> Self {
        let (sin, cos) = p.yaw.sin_cos();
        let [_, r, g, b] = p.color.to_be_bytes();
        Self {
            center: p.center,
            scale: p.size,
            yaw: [sin, cos],
            tint: [r, g, b, 255],
        }
    }
}
// Connect cross-sections of convex primitives. The end caps collapse into fans.
pub fn mesh(kind: Kind) -> Vec<Vertex> {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let sides = match kind {
        Kind::Cylinder => 10,
        Kind::Sphere => 8,
        _ => 4,
    };
    let rings = if kind == Kind::Sphere { 6 } else { 3 };
    let point = |i: usize, j: usize| {
        let angle = TAU * (i % sides) as f32 / sides as f32;
        let edge = if sides == 4 {
            let (s, c) = (angle + TAU / 8.).sin_cos();
            Vec3::new(c.signum(), 0., s.signum())
        } else {
            Vec3::new(angle.cos(), 0., angle.sin())
        };
        let p = match (kind, j) {
            (Kind::Sphere, _) => {
                let (s, c) = (FRAC_PI_2 * (2. * j as f32 / rings as f32 - 1.)).sin_cos();
                edge * c + Vec3::Y * s
            }
            (_, 0) => -Vec3::Y,
            (_, 1) => edge - Vec3::Y,
            (Kind::Pyramid, _) | (_, 3) => Vec3::Y,
            (Kind::Roof, _) => edge * Vec3::X + Vec3::Y,
            _ => edge + Vec3::Y,
        };
        p * 0.5
    };
    let mut list = Vec::new();
    for j in 0..rings {
        for i in 0..sides {
            let (a, b, c, d) = (
                point(i, j),
                point(i + 1, j),
                point(i + 1, j + 1),
                point(i, j + 1),
            );
            for [a, b, c] in [[a, c, b], [a, d, c]] {
                let norm = (b - a).cross(c - a);
                if norm.length_squared() > 1e-10 {
                    list.extend([a, b, c].map(|p| Vertex {
                        xyz: p.to_array(),
                        norm: norm.normalize().to_array(),
                    }));
                }
            }
        }
    }
    list
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closed_models_have_outward_facing_normals_and_fit_the_unit_box() {
        for kind in KINDS {
            let vertices = mesh(kind);
            assert!(vertices.len() >= 12);
            for t in vertices.as_chunks::<3>().0 {
                let a = Vec3::from(t[0].xyz);
                let normal = (Vec3::from(t[1].xyz) - a)
                    .cross(Vec3::from(t[2].xyz) - a)
                    .normalize();
                assert!(normal.dot(a) > 0.);
                for v in t {
                    assert!(Vec3::from(v.xyz).abs().max_element() <= 0.50001);
                    assert!(Vec3::from(v.norm).dot(normal) > 0.999);
                }
            }
        }
    }
}
