// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::{
    game::Game,
    view::{Camera, View},
};
use glam::Vec2;
use vcity_sim::Sim;
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Block,
    Play,
    Speed(usize),
    Lane(i32),
    Green(i32),
    Accept,
    Revert,
    Restart,
    Home,
    Above,
    Zoom(f32),
    Rotate(f32),
    Help,
    Pin,
    Panel,
    DragLane,
}
pub struct Session {
    pub view: View,
    pub cam: Camera,
    pub game: Game,
    pub pinned: bool,
    pub help: bool,
    pub panel: bool,
    pub above: bool,
    transition: Option<Camera>,
}
impl Session {
    pub fn new(view: View, sim: Sim) -> Self {
        Self {
            cam: view.camera.clone(),
            game: Game::new(sim, &view.ui),
            view,
            pinned: true,
            help: false,
            panel: true,
            above: false,
            transition: None,
        }
    }
    pub fn command(&mut self, action: Action) {
        let g = &mut self.game;
        let mut proposed = g.draft;
        let limits = g.sim.limits();
        match action {
            Action::Block => {}
            Action::Play => g.paused = !g.paused,
            Action::Speed(i) => {
                g.speed = i;
                g.paused = false;
            }
            Action::Lane(n) => {
                proposed.lane = proposed
                    .lane
                    .saturating_add_signed(n * limits.lane_step as i32)
                    .clamp(g.sim.plan().lane, limits.max_lane);
                g.edit(proposed);
            }
            Action::Green(n) => {
                proposed.green = proposed
                    .green
                    .saturating_add_signed(n)
                    .clamp(limits.min_green, limits.max_green);
                g.edit(proposed);
            }
            Action::Accept => g.accept(),
            Action::Revert => g.edit(g.sim.plan()),
            Action::Restart => {
                g.restart();
                self.help = false;
                self.panel = true;
                self.reset_camera();
            }
            Action::Home => self.reset_camera(),
            Action::Above => {
                self.above = !self.above;
                let mut goal = self.view.camera.clone();
                if self.above {
                    goal.yaw = 0.;
                    goal.tilt = goal.tilt_bounds[1];
                    goal.target[2] = self.view.road.halt_z + limits.max_lane as f32 * 0.40;
                }
                self.transition = Some(goal);
            }
            Action::Zoom(z) => {
                self.manual();
                self.cam.zoom(z);
            }
            Action::Rotate(yaw) => {
                self.manual();
                self.cam.orbit(Vec2::new(yaw, 0.));
            }
            Action::Help => self.help = !self.help,
            Action::Pin => self.pinned = !self.pinned,
            Action::Panel => self.panel = !self.panel,
            Action::DragLane => {
                self.transition = None;
                self.panel = true;
            }
        }
    }
    fn reset_camera(&mut self) {
        self.transition = Some(self.view.camera.clone());
        self.above = false;
    }
    pub fn manual(&mut self) {
        self.transition = None;
        self.above = false;
    }
    pub fn tap_map(&mut self, screen: Vec2, pos: Vec2) {
        let p = self.cam.ground(screen, pos);
        let r = &self.view.road;
        if p.x.abs() < r.halt_x
            && (-r.halt_z..r.halt_z + self.game.sim.limits().max_lane as f32).contains(&p.z)
        {
            self.panel = true;
            if !self.above {
                self.command(Action::Above);
            }
        }
    }

    pub fn drag_lane(&mut self, screen: Vec2, pixel: Vec2) {
        let r = &self.view.road;
        let limits = self.game.sim.limits();
        let base = self.game.sim.plan().lane;
        let distance = self.cam.ground(screen, pixel).z - r.halt_z;
        let steps = ((distance - base as f32) / limits.lane_step as f32)
            .round()
            .max(0.) as u32;
        let mut p = self.game.draft;
        p.lane = (base + steps * limits.lane_step).min(limits.max_lane);
        self.game.edit(p);
    }
    pub fn needs_frame(&self) -> bool {
        self.transition.is_some()
            || (!self.game.sim.finished() && (!self.game.paused || self.game.projection.is_none()))
    }

    pub fn advance(&mut self, dt: f32) {
        self.game.advance(dt, &self.view.ui.speed);
        if let Some(t) = &self.transition {
            let f = 1. - (-dt * 12.).exp();
            for (p, d) in self.cam.target.iter_mut().zip(t.target) {
                *p += (d - *p) * f;
            }
            self.cam.height += (t.height - self.cam.height) * f;
            self.cam.tilt += (t.tilt - self.cam.tilt) * f;
            let turn = (t.yaw - self.cam.yaw + 180.).rem_euclid(360.) - 180.;
            self.cam.yaw += turn * f;
            if turn.abs() < 0.01
                && (self.cam.height - t.height).abs() < 0.01
                && (self.cam.tilt - t.tilt).abs() < 0.01
                && glam::Vec3::from(self.cam.target).distance(t.target.into()) < 0.01
            {
                self.cam = t.clone();
                self.transition = None;
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paused_session_sleeps_except_while_the_view_or_forecast_changes() {
        let view = View::parse(include_str!("../assets/bridge.json")).unwrap();
        let sim = Sim::new(include_str!("../assets/traffic.json")).unwrap();
        let mut s = Session::new(view, sim);
        assert!(s.needs_frame());
        s.command(Action::Play);
        assert!(!s.needs_frame());
        s.command(Action::Above);
        assert!(s.needs_frame());
        for _ in 0..120 {
            s.advance(1. / 60.);
        }
        assert!(!s.needs_frame());
        assert_eq!(s.game.sim.seconds(), 0.);
        s.command(Action::Lane(1));
        assert!(s.needs_frame());
        s.command(Action::Restart);
        while !s.game.sim.finished() {
            s.advance(0.1);
        }
        assert!(!s.needs_frame());
    }

    #[test]
    fn drag_snaps_to_valid_length_and_charges_only_on_approval() {
        let view = View::parse(include_str!("../assets/bridge.json")).unwrap();
        let sim = Sim::new(include_str!("../assets/traffic.json")).unwrap();
        let mut s = Session::new(view, sim);
        let size = Vec2::from(s.view.ui.window);
        let r = &s.view.road;
        let old = s.game.sim.plan();
        let cash = s.game.sim.budget();
        let limits = s.game.sim.limits();
        let point = s.cam.project(
            size,
            glam::vec3(r.turn_x, 0., r.halt_z + limits.max_lane as f32),
        );
        s.drag_lane(size, point);
        s.command(Action::Green(1));
        assert_eq!(s.game.draft.lane, limits.max_lane);
        assert_eq!(s.game.draft.green, old.green + 1);
        assert_eq!(s.game.sim.budget(), cash);
        assert_eq!(s.game.sim.plan(), old);
        s.command(Action::Accept);
        let remaining = s.game.sim.budget();
        assert!(remaining < cash);
        s.command(Action::Accept);
        assert_eq!(s.game.sim.budget(), remaining);
        s.command(Action::Restart);
        assert_eq!(s.game.sim.plan(), old);
    }

    #[test]
    fn tap_selects_the_same_junction_on_desktop_and_tablet() {
        let view = View::parse(include_str!("../assets/bridge.json")).unwrap();
        let sim = Sim::new(include_str!("../assets/traffic.json")).unwrap();
        let mut s = Session::new(view, sim);
        let screen = Vec2::from(s.view.ui.window);
        s.command(Action::Panel);
        s.tap_map(screen, s.cam.project(screen, glam::Vec3::ZERO));
        assert!(s.panel && s.above);
        s.command(Action::Panel);
        s.tap_map(screen, Vec2::ZERO);
        assert!(!s.panel);
    }
}
