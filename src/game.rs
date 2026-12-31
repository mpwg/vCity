// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::view::Layout;
use std::sync::mpsc::{self, Receiver, Sender};
use vcity_sim::{DT, Plan, Sim, Stats};

fn forecast(mut sim: Sim, plan: Plan) -> Stats {
    sim.apply(plan)
        .expect("only valid snapshots enter the worker");
    while !sim.finished() {
        sim.tick()
    }
    sim.stats()
}
struct Job {
    id: u64,
    sim: Sim,
    plan: Plan,
}
#[derive(Clone, Copy)]
pub struct Projection {
    pub start: f32,
    pub without: Stats,
    pub with: Stats,
}
pub struct Game {
    pub sim: Sim,
    initial: Sim,
    pub draft: Plan,
    pub baseline: Stats,
    pub paused: bool,
    pub speed: usize,
    pub projection: Option<Projection>,
    pub message: String,
    pub alpha: f32,
    start_speed: usize,
    revision: u64,
    jobs: Sender<Job>,
    results: Receiver<(u64, Projection)>,
}
impl Game {
    pub fn new(sim: Sim, layout: &Layout) -> Self {
        let (jobs, pending) = mpsc::channel::<Job>();
        let (report, results) = mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(mut job) = pending.recv() {
                // Keep only the newest geometry while the handle is moving.
                while let Ok(newer) = pending.try_recv() {
                    job = newer;
                }
                let start = job.sim.seconds();
                let without = forecast(job.sim.clone(), job.sim.plan());
                let with = if job.plan == job.sim.plan() {
                    without
                } else {
                    forecast(job.sim, job.plan)
                };
                if report
                    .send((
                        job.id,
                        Projection {
                            start,
                            without,
                            with,
                        },
                    ))
                    .is_err()
                {
                    break;
                }
            }
        });
        let draft = sim.plan();
        let baseline = forecast(sim.clone(), draft);
        Self {
            sim: sim.clone(),
            initial: sim,
            draft,
            baseline,
            paused: false,
            speed: layout.start_speed,
            start_speed: layout.start_speed,
            projection: Some(Projection {
                start: 0.,
                without: baseline,
                with: baseline,
            }),
            message: String::new(),
            revision: 0,
            alpha: 0.,
            jobs,
            results,
        }
    }
    pub fn restart(&mut self) {
        self.sim = self.initial.clone();
        self.draft = self.sim.plan();
        self.message.clear();
        self.speed = self.start_speed;
        self.paused = false;
        self.alpha = 0.;
        self.revision += 1;
        self.projection = Some(Projection {
            start: 0.,
            without: self.baseline,
            with: self.baseline,
        });
    }
    pub fn advance(&mut self, dt: f32, speeds: &[f32]) {
        if !self.paused && !self.sim.finished() {
            self.alpha += dt.min(0.1) * speeds[self.speed] / DT;
            while self.alpha >= 1. && !self.sim.finished() {
                self.sim.tick();
                self.alpha -= 1.;
            }
            if self.sim.finished() {
                self.alpha = 1.;
                self.draft = self.sim.plan();
            }
        }
        while let Ok((id, p)) = self.results.try_recv() {
            if self.revision == id {
                self.projection = Some(p);
            }
        }
    }
    pub fn edit(&mut self, plan: Plan) {
        if self.sim.finished() || plan == self.draft {
            return;
        }
        if let Err(e) = self.sim.cost(plan) {
            self.message = e;
            return;
        }
        self.message.clear();
        self.draft = plan;
        self.request();
    }
    fn request(&mut self) {
        self.revision += 1;
        self.projection = None;
        if self
            .jobs
            .send(Job {
                id: self.revision,
                sim: self.sim.clone(),
                plan: self.draft,
            })
            .is_err()
        {
            self.message = "Prognose nicht verfügbar".into();
        }
    }
    pub fn accept(&mut self) {
        if self.draft == self.sim.plan() {
            return;
        }
        match self.sim.apply(self.draft) {
            Ok(()) => {
                self.message = "Änderung übernommen".into();
                self.request();
            }
            Err(e) => self.message = e,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_runs_to_eight_without_billing_the_current_city() {
        let mut sim = Sim::new(include_str!("../assets/traffic.json")).unwrap();
        let initial = sim.plan();
        let plan = Plan {
            green: initial.green + 4,
            lane: sim.limits().max_lane,
        };
        let before = sim.budget();
        let expected = forecast(sim.clone(), plan);
        let baseline = forecast(sim.clone(), initial);
        assert!(expected.arrived > baseline.arrived);
        assert!(expected.cross_arrived < baseline.cross_arrived);
        assert_eq!(sim.budget(), before);
        assert_eq!(sim.seconds(), 0.);
        sim.apply(plan).unwrap();
        while !sim.finished() {
            sim.tick()
        }
        assert_eq!(sim.stats(), expected);
    }
    #[test]
    fn restart_discards_pending_preview_and_restores_budget() {
        let sim = Sim::new(include_str!("../assets/traffic.json")).unwrap();
        let view = crate::view::View::parse(include_str!("../assets/bridge.json")).unwrap();
        let mut game = Game::new(sim.clone(), &view.ui);
        game.edit(Plan {
            lane: sim.limits().max_lane,
            ..sim.plan()
        });
        game.accept();
        game.advance(0.1, &view.ui.speed);
        assert!(game.sim.budget() < sim.budget());
        game.restart();
        game.paused = true;
        game.advance(0.1, &view.ui.speed);
        assert_eq!(game.sim.budget(), sim.budget());
        assert_eq!(game.sim.seconds(), 0.);
        assert_eq!(game.draft, sim.plan());
        assert_eq!(game.projection.unwrap().with, game.baseline);
    }
}
