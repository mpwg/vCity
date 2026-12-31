// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::{
    controls::{Action, Session},
    hud::Hits,
    view::Camera,
};
use glam::{Vec2, vec2, vec3};
use winit::event::TouchPhase;

const TAP_SLOP: f32 = 8.;

#[derive(Default)]
pub struct Gestures {
    fingers: Vec<(u64, Vec2)>,
    mode: Mode,
}

#[derive(Default)]
enum Mode {
    #[default]
    Blocked,
    Button(Action),
    Lane(Vec2),
    Tap(Vec2),
    Pan,
    Pair {
        start: [Vec2; 2],
        camera: Camera,
    },
}

impl Gestures {
    pub fn event(
        &mut self,
        phase: TouchPhase,
        id: u64,
        pos: Vec2,
        screen: Vec2,
        hits: &Hits,
        session: &mut Session,
    ) {
        use TouchPhase::*;
        if phase == Cancelled {
            *self = Self::default();
            return;
        }
        let index = self.fingers.iter().position(|&(finger, _)| finger == id);
        if phase == Started {
            if index.is_some() {
                return;
            }
            self.mode = match (self.fingers.as_slice(), hits.at(pos)) {
                ([], Some(Action::DragLane)) => {
                    session.command(Action::DragLane);
                    let r = &session.view.road;
                    let end = vec3(r.turn_x, 0., r.halt_z + session.game.draft.lane as f32);
                    Mode::Lane(session.cam.project(screen, end) - pos)
                }
                ([], Some(action)) => Mode::Button(action),
                ([], None) => Mode::Tap(pos),
                ([(_, first)], None) if matches!(self.mode, Mode::Tap(_) | Mode::Pan) => {
                    Mode::Pair {
                        start: [*first, pos],
                        camera: session.cam.clone(),
                    }
                }
                // A gesture involving a HUD control or a third finger stays
                // captured until every finger lifts.
                _ => Mode::Blocked,
            };
            self.fingers.push((id, pos));
            return;
        }

        let Some(index) = index else { return };
        let prev = std::mem::replace(&mut self.fingers[index].1, pos);
        let ended = phase == Ended;
        if let Mode::Tap(start) = self.mode
            && start.distance(pos) >= TAP_SLOP
        {
            self.mode = Mode::Pan;
        }
        match &self.mode {
            Mode::Button(action) => {
                if hits.at(pos) != Some(*action) {
                    self.mode = Mode::Blocked;
                } else if ended {
                    session.command(*action);
                }
            }
            Mode::Lane(offset) => session.drag_lane(screen, pos + *offset),
            Mode::Tap(_) if ended && hits.at(pos).is_none() => session.tap_map(screen, pos),
            Mode::Pan if pos != prev => {
                session.manual();
                let cam = &mut session.cam;
                cam.pan(cam.ground(screen, prev) - cam.ground(screen, pos));
            }
            Mode::Pair { start, camera } if pos != prev => {
                let current = [self.fingers[0].1, self.fingers[1].1];
                transform(session, screen, camera, *start, current);
            }
            _ => {}
        }
        if ended {
            self.fingers.remove(index);
            if matches!(self.mode, Mode::Pair { .. }) {
                self.mode = Mode::Pan;
            }
        }
    }
}

// Android reports each finger separately. Recompute from the initial pair so
// the order of the updates cannot introduce drift at zoom or tilt limits.
fn transform(
    session: &mut Session,
    screen: Vec2,
    camera: &Camera,
    [a, b]: [Vec2; 2],
    [p, q]: [Vec2; 2],
) {
    let (from, to) = (b - a, q - p);
    if from.length() < TAP_SLOP || to.length() < TAP_SLOP {
        return;
    }
    let (dy, other) = (p.y - a.y, q.y - b.y);
    // Only the shared vertical travel tilts the view.
    let slide = if dy * other > 0. {
        dy.signum() * dy.abs().min(other.abs())
    } else {
        0.
    };
    session.manual();
    let cam = &mut session.cam;
    cam.clone_from(camera);
    let anchor = cam.ground(screen, (a + b) / 2.);
    cam.zoom(from.length() / to.length());
    cam.orbit(vec2(from.angle_to(to).to_degrees(), -slide * 0.24));
    let center = (p + q) / 2. - Vec2::Y * slide;
    cam.pan(anchor - cam.ground(screen, center));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{hud, view::View};
    use TouchPhase::*;
    use glam::{Vec3, vec2, vec3};
    use vcity_sim::Sim;

    const SIZE: Vec2 = vec2(1440., 900.);

    struct Screen {
        session: Session,
        hits: Hits,
        gestures: Gestures,
    }
    impl Screen {
        fn new() -> Self {
            let session = Session::new(
                View::parse(include_str!("../assets/bridge.json")).unwrap(),
                Sim::new(include_str!("../assets/traffic.json")).unwrap(),
            );
            let mut hits = Hits::default();
            let mut output = egui::Context::default().run_pass(Default::default(), |ctx| {
                hits = hud::paint(ctx, &session, SIZE, Vec2::ZERO);
            });
            output.textures_delta.clear();
            Self {
                session,
                hits,
                gestures: Gestures::default(),
            }
        }

        fn touch(&mut self, phase: TouchPhase, id: u64, pos: Vec2) {
            self.gestures
                .event(phase, id, pos, SIZE, &self.hits, &mut self.session);
        }
    }

    #[test]
    fn button_commits_only_once_on_release_and_can_be_cancelled() {
        let mut s = Screen::new();
        let plus = vec2(1383., 481.);
        assert_eq!(s.hits.at(plus), Some(Action::Green(1)));
        let green = s.session.game.draft.green;
        s.touch(Started, 9, plus);
        s.touch(Cancelled, 9, plus);
        s.touch(Ended, 9, plus);
        s.touch(Started, 9, plus);
        s.touch(Moved, 9, plus + Vec2::X);
        assert_eq!(s.session.game.draft.green, green);
        s.touch(Ended, 9, plus);
        s.touch(Ended, 9, plus);
        assert_eq!(s.session.game.draft.green, green + 1);
    }

    #[test]
    fn dragging_from_hud_never_moves_the_map_or_taps_through() {
        let mut s = Screen::new();
        let crossing = s.session.cam.project(SIZE, Vec3::ZERO);
        let target = s.session.cam.target;
        let green = s.session.game.draft.green;
        for hud in [vec2(40., 40.), vec2(1383., 481.)] {
            assert!(s.hits.at(hud).is_some());
            s.touch(Started, 1, hud);
            s.touch(Moved, 1, crossing);
            s.touch(Ended, 1, crossing);
            s.touch(Started, 1, crossing);
            s.touch(Started, 2, hud);
            s.touch(Moved, 2, crossing + vec2(50., 0.));
            s.touch(Ended, 2, crossing);
            s.touch(Ended, 1, crossing);
        }
        assert_eq!(s.session.cam.target, target);
        assert_eq!(s.session.cam.height, s.session.view.camera.height);
        assert_eq!(s.session.game.draft.green, green);
        assert!(!s.session.above);
        s.touch(Started, 1, crossing);
        s.touch(Ended, 1, crossing + Vec2::ONE);
        assert!(s.session.above);
    }

    #[test]
    fn a_drag_returning_to_the_crossing_is_not_a_tap() {
        let mut s = Screen::new();
        let crossing = s.session.cam.project(SIZE, Vec3::ZERO);
        let moved = crossing + vec2(80., 30.);
        s.touch(Started, 1, crossing);
        s.touch(Moved, 1, moved);
        assert!(s.session.cam.ground(SIZE, moved).length() < 0.001);
        s.touch(Ended, 1, crossing);
        assert!(s.session.cam.ground(SIZE, crossing).length() < 0.001);
        assert!(!s.session.above);
    }

    #[test]
    fn lane_drag_uses_the_release_position_and_only_edits_the_draft() {
        let mut s = Screen::new();
        let handle = s.session.cam.project(SIZE, vec3(0., 0., 52.));
        let end = s.session.cam.project(SIZE, vec3(0., 0., 76.));
        assert_eq!(s.hits.at(handle), Some(Action::DragLane));
        let target = s.session.cam.target;
        s.touch(Started, 1, handle);
        s.touch(Moved, 1, (handle + end) / 2.);
        assert_eq!(s.session.game.draft.lane, 54);
        s.touch(Ended, 1, end);
        assert_eq!(s.session.game.draft.lane, 66);
        assert_eq!(s.session.game.sim.plan().lane, 42);
        assert_eq!(s.session.cam.target, target);
    }

    #[test]
    fn pinch_and_twist_keep_the_map_under_the_fingers_and_suppress_taps() {
        let mut s = Screen::new();
        let mid = s.session.cam.project(SIZE, Vec3::ZERO);
        let height = s.session.cam.height;
        let tilt = s.session.cam.tilt;
        let yaw = s.session.cam.yaw;
        s.touch(Started, 3, mid - Vec2::X * 50.);
        s.touch(Started, 8, mid + Vec2::X * 50.);
        s.touch(Moved, 3, mid - Vec2::Y * 100.);
        s.touch(Moved, 8, mid + Vec2::Y * 100.);
        assert!((s.session.cam.height - height / 2.).abs() < 0.001);
        assert!((s.session.cam.yaw - yaw - 90.).abs() < 0.001);
        assert!((s.session.cam.tilt - tilt).abs() < 0.001);
        assert!(s.session.cam.ground(SIZE, mid).length() < 0.001);
        s.touch(Ended, 3, mid - Vec2::Y * 100.);
        s.touch(Ended, 8, mid + Vec2::Y * 100.);
        assert!(!s.session.above);
        s.touch(Started, 8, mid);
        s.touch(Started, 3, mid + Vec2::X * 100.);
        s.touch(Ended, 3, mid + Vec2::X * 100.);
        s.touch(Ended, 8, mid);
        assert!(!s.session.above);
    }

    #[test]
    fn parallel_vertical_drag_tilts_without_zooming_then_one_finger_can_pan() {
        let mut s = Screen::new();
        let a = vec2(580., 410.);
        let b = vec2(820., 410.);
        let up = vec2(0., -60.);
        let tilt = s.session.cam.tilt;
        let height = s.session.cam.height;
        let yaw = s.session.cam.yaw;
        s.touch(Started, 42, a);
        s.touch(Started, 9, b);
        s.touch(Moved, 42, a + up);
        s.touch(Moved, 9, b + up);
        assert!(s.session.cam.tilt > tilt);
        assert!((s.session.cam.height - height).abs() < 0.001);
        assert!((s.session.cam.yaw - yaw).abs() < 0.001);
        s.touch(Ended, 9, b + up);
        let anchor = s.session.cam.ground(SIZE, a + up);
        s.touch(Moved, 42, a);
        assert!(s.session.cam.ground(SIZE, a).distance(anchor) < 0.001);
        s.touch(Cancelled, 42, a);
        let target = s.session.cam.target;
        s.touch(Moved, 42, b);
        s.touch(Ended, 42, b);
        assert_eq!(s.session.cam.target, target);
    }
}
