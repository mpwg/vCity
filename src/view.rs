// SPDX-License-Identifier: AGPL-3.0-or-later
use glam::{Mat4, Vec2, Vec3};
use serde::Deserialize;

#[derive(Clone, Deserialize)]
pub struct View {
    pub schema: u32,
    pub camera: Camera,
    pub road: Road,
    pub ui: Layout,
}
#[derive(Clone, Deserialize)]
pub struct Layout {
    pub window: [f32; 2],
    pub margin: f32,
    pub width: f32,
    pub row: f32,
    pub gap: f32,
    pub top: f32,
    pub button: f32,
    pub radius: f32,
    pub unit: f32,
    pub speed: Vec<f32>,
    pub start_speed: usize,
}
#[derive(Clone, Deserialize)]
pub struct Road {
    pub extent: f32,
    pub north_south_width: f32,
    pub east_west_width: f32,
    pub pavement: f32,
    pub halt_z: f32,
    pub halt_x: f32,
    pub turn_x: f32,
    pub through_x: f32,
    pub cross_z: f32,
    pub taper: f32,
    pub stripe_interval: f32,
    pub crosswalk: f32,
    pub lamp_interval: f32,
    pub asphalt: String,
    pub curb: String,
    pub paving: String,
    pub line: String,
    pub lane_highlight: String,
    pub post: String,
}
#[derive(Clone, Deserialize)]
pub struct Camera {
    pub target: [f32; 3],
    pub yaw: f32,
    pub tilt: f32,
    pub height: f32,
    pub zoom_bounds: [f32; 2],
    pub tilt_bounds: [f32; 2],
    pub pan_bound: f32,
    pub sun: [f32; 3],
    pub shadow_span: f32,
}
impl View {
    pub fn parse(json: &str) -> Result<Self, String> {
        let v: Self = serde_json::from_str(json).map_err(|e| format!("bridge.json · {e}"))?;
        let (c, u, r) = (&v.camera, &v.ui, &v.road);
        if v.schema != 1
            || ![
                u.width,
                u.margin,
                u.top,
                u.row,
                u.button,
                u.unit,
                u.gap,
                u.radius,
                u.window[0],
                u.window[1],
                c.zoom_bounds[0],
                c.pan_bound,
                c.shadow_span,
            ]
            .iter()
            .all(|n| n.is_finite() && *n > 0.)
            || !(c.zoom_bounds[0]..=c.zoom_bounds[1]).contains(&c.height)
            || !(c.tilt_bounds[0]..=c.tilt_bounds[1]).contains(&c.tilt)
            || c.tilt_bounds[0] <= 0.
            || c.tilt_bounds[1] >= 90.
            || c.sun[1] <= 0.
            || u.start_speed >= u.speed.len()
            || u.speed.iter().any(|n| !n.is_finite() || *n <= 0.)
        {
            return Err("bridge.json · Ungültige Version, Kamera oder Bedienflächen".into());
        }
        if r.extent < r.halt_z
            || r.extent > 1000.
            || r.stripe_interval < 1.
            || r.lamp_interval < 1.
            || r.crosswalk <= 0.
            || r.taper <= 0.
            || r.pavement <= 0.
            || r.halt_x <= r.north_south_width / 2.
            || r.halt_z <= r.east_west_width / 2.
            || r.through_x <= r.turn_x
            || r.turn_x.abs() >= r.north_south_width / 2.
            || r.cross_z <= 0.
            || r.cross_z >= r.east_west_width / 2.
            || r.through_x >= r.north_south_width / 2.
            || [
                &r.asphalt,
                &r.curb,
                &r.paving,
                &r.line,
                &r.lane_highlight,
                &r.post,
            ]
            .iter()
            .any(|s| s.len() != 6 || u32::from_str_radix(s, 16).is_err())
        {
            return Err("bridge.json · Maße oder Farbe des Straßenprofils ungültig".into());
        }
        Ok(v)
    }
}
impl Camera {
    pub fn matrix(&self, screen: Vec2) -> Mat4 {
        let (s, c) = self.yaw.to_radians().sin_cos();
        let (y, xz) = self.tilt.to_radians().sin_cos();
        let target = Vec3::from(self.target);
        let half = self.height * 0.5;
        let width = half * screen.x / screen.y;
        let far = self.shadow_span * 4.;
        glam::camera::rh::proj::directx::orthographic(-width, width, -half, half, 0.1, far)
            * glam::camera::rh::view::look_at_mat4(
                target + Vec3::new(s * xz, y, c * xz) * far * 0.5,
                target,
                Vec3::Y,
            )
    }
    pub fn ground(&self, screen: Vec2, pixel: Vec2) -> Vec3 {
        let xy = (pixel * 2. / screen - 1.) * Vec2::new(1., -1.);
        let inv = self.matrix(screen).inverse();
        let a = inv.project_point3(xy.extend(0.));
        let b = inv.project_point3(xy.extend(1.));
        a.lerp(b, a.y / (a.y - b.y))
    }
    pub fn project(&self, screen: Vec2, point: Vec3) -> Vec2 {
        (self.matrix(screen).project_point3(point).truncate() * Vec2::new(1., -1.) + 1.)
            * screen
            * 0.5
    }
    pub fn pan(&mut self, delta: Vec3) {
        let t = Vec3::from(self.target) + delta;
        self.target = [
            t.x.clamp(-self.pan_bound, self.pan_bound),
            0.,
            t.z.clamp(-self.pan_bound, self.pan_bound),
        ];
    }
    pub fn zoom(&mut self, factor: f32) {
        self.height = (self.height * factor).clamp(self.zoom_bounds[0], self.zoom_bounds[1]);
    }
    pub fn orbit(&mut self, angle: Vec2) {
        self.yaw = (self.yaw + angle.x).rem_euclid(360.);
        self.tilt = (self.tilt + angle.y).clamp(self.tilt_bounds[0], self.tilt_bounds[1]);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = include_str!("../assets/bridge.json");
    #[test]
    fn rejects_invalid_layout_and_unbounded_geometry() {
        for field in ["/ui/width", "/road/stripe_interval", "/camera/height"] {
            let mut j: serde_json::Value = serde_json::from_str(SOURCE).unwrap();
            *j.pointer_mut(field).unwrap() = 0.into();
            assert!(View::parse(&j.to_string()).is_err(), "accepted {field}");
        }
    }
    #[test]
    fn pick_lane_after_rotating_and_resizing() {
        let v = View::parse(SOURCE).unwrap();
        let mut cam = v.camera;
        let size = Vec2::from(v.ui.window);
        let point = Vec3::new(v.road.turn_x, 0., v.road.halt_z);
        for screen in [size, size.yx()] {
            for yaw in [cam.yaw, cam.yaw + 90.] {
                cam.yaw = yaw;
                let ndc = cam.matrix(screen).project_point3(point);
                let pixel = (ndc.truncate() * Vec2::new(1., -1.) + 1.) * screen * 0.5;
                assert!(cam.ground(screen, pixel).distance(point) < 0.001);
                assert!((0.0..1.0).contains(&ndc.z));
            }
        }
    }
    use glam::Vec2Swizzles;
}
