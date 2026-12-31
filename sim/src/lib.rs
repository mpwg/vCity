// SPDX-License-Identifier: AGPL-3.0-or-later
//! Fixed-step traffic model. Distances are measured along routes in metres.
//! Scene data and the arrival timetable are immutable across forecast copies.

mod scenario;
#[cfg(test)]
mod tests;

use scenario::{Kind, Motion, Scenario};
use serde::Deserialize;
use std::sync::Arc;

const HZ: u32 = 10;
pub const DT: f32 = 1.0 / HZ as f32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// Protected left green, seconds per cycle.
    pub green: u32,
    /// Length of the left pocket in metres.
    pub lane: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub min_green: u32,
    pub max_green: u32,
    pub cycle: u32,
    pub max_lane: u32,
    pub lane_step: u32,
    pub cost_per_step: u32,
    pub marking_seconds: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Works {
    None,
    Clearing,
    Marking(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lights {
    pub left: bool,
    pub straight: bool,
    pub cross: bool,
    /// Seconds left in this phase, including an all-red interval if currently red on all arms.
    pub remaining: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Left,
    Straight,
    EastWest,
    WestEast,
    NorthSouth,
}

impl Route {
    fn approach(self) -> usize {
        match self {
            Self::Left | Self::Straight => 0,
            Self::NorthSouth => 1,
            Self::EastWest => 2,
            Self::WestEast => 3,
        }
    }

    fn green(self, lights: Lights) -> bool {
        match self {
            Self::Left => lights.left,
            Self::Straight | Self::NorthSouth => lights.straight,
            Self::EastWest | Self::WestEast => lights.cross,
        }
    }

    fn cross(self) -> bool {
        matches!(self, Self::EastWest | Self::WestEast)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vehicle {
    pub id: u32,
    pub bus: bool,
    pub people: u32,
    pub route: Route,
    /// Front bumper to stop line, positive before the line.
    pub distance: f32,
    pub speed: f32,
    pub length: f32,
    /// Lateral progress from the shared approach into the left pocket.
    pub turn_fraction: f32,
    stopped_ticks: u32,
}

/// All counts refer to people. Waiting is a subset of traveling.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Stats {
    pub arrived: u32,
    pub traveling: u32,
    pub waiting: u32,
    pub bus_arrived: u32,
    pub bus_waiting: u32,
    pub cross_arrived: u32,
    pub cross_waiting: u32,
}

#[derive(Clone)]
struct Departure {
    next_tick: u32,
    index: usize,
}

#[derive(Clone)]
pub struct Sim {
    scene: Arc<Scenario>,
    ticks: u32,
    active: Plan,
    planned: Plan,
    budget: u32,
    marking_ticks: u32,
    departures: Vec<Departure>,
    vehicles: [Vec<Vehicle>; 4],
    next_id: u32,
    arrivals: Stats,
}

impl Sim {
    pub fn new(json: &str) -> Result<Self, String> {
        let scene = Arc::new(Scenario::parse(json)?);
        let initial = &scene.initial;
        let mut sim = Self {
            scene: scene.clone(),
            ticks: 0,
            active: initial.plan,
            planned: initial.plan,
            budget: initial.budget,
            marking_ticks: 0,
            departures: scene
                .demand
                .iter()
                .map(|stream| Departure {
                    next_tick: stream.start_ds,
                    index: 0,
                })
                .collect(),
            vehicles: Default::default(),
            next_id: 0,
            arrivals: Stats::default(),
        };
        for &kind in &initial.south {
            let people = if kind == Kind::Bus {
                initial.bus_people
            } else {
                1
            };
            sim.spawn(kind, people, true);
        }
        for (kind, count) in [
            (Kind::NorthSouth, initial.north),
            (Kind::EastWest, initial.east),
            (Kind::WestEast, initial.west),
        ] {
            for _ in 0..count {
                sim.spawn(kind, 1, true);
            }
        }
        Ok(sim)
    }

    pub fn seconds(&self) -> f32 {
        self.ticks as f32 / HZ as f32
    }
    pub fn finished(&self) -> bool {
        self.ticks >= self.scene.duration_seconds * HZ
    }
    pub fn plan(&self) -> Plan {
        self.planned
    }
    pub fn active(&self) -> Plan {
        self.active
    }
    pub fn limits(&self) -> Limits {
        self.scene.limits
    }
    pub fn budget(&self) -> u32 {
        self.budget
    }
    pub fn vehicles(&self) -> impl Iterator<Item = &Vehicle> {
        self.vehicles.iter().flatten()
    }

    pub fn stats(&self) -> Stats {
        let mut stats = self.arrivals;
        for v in self.vehicles() {
            stats.traveling += v.people;
            if v.speed < self.scene.motion.waiting_mps {
                stats.waiting += v.people;
                if v.bus {
                    stats.bus_waiting += v.people;
                }
                if v.route.cross() {
                    stats.cross_waiting += v.people;
                }
            }
        }
        stats
    }

    /// Longest uninterrupted stop among buses currently waiting, in seconds.
    pub fn bus_delay(&self) -> f32 {
        self.vehicles()
            .filter(|v| v.bus)
            .map(|v| v.stopped_ticks)
            .max()
            .unwrap_or(0) as f32
            / HZ as f32
    }

    pub fn cost(&self, plan: Plan) -> Result<u32, String> {
        let limits = self.limits();
        if self.finished() {
            return Err("Die Morgenfahrt ist beendet.".into());
        }
        if !(limits.min_green..=limits.max_green).contains(&plan.green) {
            return Err("Grünzeit außerhalb des zulässigen Bereichs.".into());
        }
        let Some(extra) = plan.lane.checked_sub(self.planned.lane) else {
            return Err("Beauftragte Markierungen bleiben bestehen.".into());
        };
        if plan.lane > limits.max_lane || !extra.is_multiple_of(limits.lane_step) {
            return Err("Ungültige Spurlänge.".into());
        }
        if extra != 0 && self.works() != Works::None {
            return Err("Die Markierung ist bereits beauftragt.".into());
        }
        (extra / limits.lane_step)
            .checked_mul(limits.cost_per_step)
            .filter(|cost| *cost <= self.budget)
            .ok_or_else(|| "Budget reicht nicht aus.".into())
    }

    pub fn apply(&mut self, plan: Plan) -> Result<(), String> {
        self.budget -= self.cost(plan)?;
        self.planned = plan;
        Ok(())
    }

    pub fn works(&self) -> Works {
        if self.planned.lane == self.active.lane {
            Works::None
        } else if self.marking_ticks > 0 {
            Works::Marking(self.marking_ticks as f32 / HZ as f32)
        } else {
            Works::Clearing
        }
    }

    pub fn cross_green(&self, plan: Plan) -> u32 {
        (self.limits().cycle - self.scene.straight_seconds - 3 * self.scene.clearance_seconds)
            .saturating_sub(plan.green)
    }

    fn cycle_tick(&self) -> u32 {
        self.ticks % (self.limits().cycle * HZ)
    }

    pub fn next_cycle(&self) -> f32 {
        (self.limits().cycle * HZ - self.cycle_tick()) as f32 / HZ as f32
    }

    pub fn lights(&self) -> Lights {
        let clear = self.scene.clearance_seconds;
        let mut tick = self.cycle_tick();
        let phases = [
            self.scene.straight_seconds,
            clear,
            self.active.green,
            clear,
            self.cross_green(self.active),
            clear,
        ];
        for (phase, duration) in phases.into_iter().enumerate() {
            let ticks = duration * HZ;
            if tick < ticks {
                return Lights {
                    straight: phase == 0,
                    left: phase == 2,
                    cross: phase == 4,
                    remaining: (ticks - tick) as f32 / HZ as f32,
                };
            }
            tick -= ticks;
        }
        unreachable!("validated phases cover one complete cycle")
    }

    fn spawn(&mut self, kind: Kind, people: u32, standing: bool) {
        let m = &self.scene.motion;
        let route = kind.route();
        let queue = &mut self.vehicles[route.approach()];
        let back = queue.last();
        let tail = back.map_or(0., |v| v.distance + v.length + m.gap_m);
        let distance = if standing {
            tail
        } else {
            tail.max(m.approach_m)
        };
        let speed = if standing {
            0.
        } else if distance <= tail {
            back.map_or(0., |v| v.speed)
        } else {
            m.speed_mps
        };
        let bus = kind == Kind::Bus;
        queue.push(Vehicle {
            id: self.next_id,
            bus,
            route,
            people,
            distance,
            speed,
            length: if bus { m.bus_m } else { m.car_m },
            turn_fraction: turn_fraction(route, distance, self.active.lane as f32, m),
            stopped_ticks: 0,
        });
        self.next_id += 1;
    }

    pub fn tick(&mut self) {
        if self.finished() {
            return;
        }
        for i in 0..self.departures.len() {
            let departure = &mut self.departures[i];
            if departure.next_tick == self.ticks {
                let stream = &self.scene.demand[i];
                let kind = stream.kind;
                let passengers = stream.people[departure.index % stream.people.len()];
                departure.next_tick = departure
                    .next_tick
                    .saturating_add(stream.headways_ds[departure.index % stream.headways_ds.len()]);
                departure.index += 1;
                self.spawn(kind, passengers, false);
            }
        }
        let lights = self.lights();
        let lane = self.active.lane as f32;
        let closure = (self.planned.lane > self.active.lane).then_some(self.planned.lane as f32);
        let m = &self.scene.motion;
        for queue in &mut self.vehicles {
            // Ordered by departure. Cars can overtake only after fully clearing
            // the common approach, so the two lane tails suffice as leaders.
            let mut tails: [Option<Vehicle>; 2] = [None, None];
            queue.retain_mut(|v| {
                let side = usize::from(v.route == Route::Left);
                let mut stop = if v.distance >= 0. && !v.route.green(lights) {
                    0.
                } else {
                    f32::NEG_INFINITY
                };
                if let Some(line) = closure
                    && v.route.approach() == 0
                    && v.distance >= line
                {
                    stop = line;
                }
                let mut gap = v.distance - stop;
                let mut ahead_speed = 0.;
                for leader in [
                    tails[side],
                    tails[1 - side].filter(|other| {
                        // Only pass once the car ahead has left the taper.
                        if other.route == Route::Left {
                            other.turn_fraction < 1.
                        } else {
                            other.distance + other.length > lane - m.taper_m
                        }
                    }),
                ]
                .into_iter()
                .flatten()
                {
                    let free = v.distance - (leader.distance + leader.length + m.gap_m);
                    if free < gap {
                        gap = free;
                        ahead_speed = leader.speed;
                    }
                }
                v.drive(m, gap.max(0.), ahead_speed, lane);
                if v.distance > -m.exit_m {
                    tails[side] = Some(*v);
                    true
                } else {
                    self.arrivals.arrived += v.people;
                    if v.bus {
                        self.arrivals.bus_arrived += v.people;
                    }
                    if v.route.cross() {
                        self.arrivals.cross_arrived += v.people;
                    }
                    false
                }
            });
        }
        if let Some(line) = closure {
            if self.marking_ticks > 0 {
                self.marking_ticks -= 1;
                if self.marking_ticks == 0 {
                    self.active.lane = self.planned.lane;
                }
            } else if self.vehicles[0]
                .iter()
                // The old taper is repainted, too. Changing its lateral
                // offset under a stopped vehicle would move it sideways.
                .all(|v| v.distance >= line || v.distance + v.length <= lane - m.taper_m)
            {
                self.marking_ticks = self.limits().marking_seconds * HZ;
            }
        }
        self.ticks += 1;
        if self.cycle_tick() == 0 {
            self.active.green = self.planned.green;
        }
    }
}

fn turn_fraction(route: Route, distance: f32, lane: f32, m: &Motion) -> f32 {
    if route != Route::Left {
        return 0.;
    }
    let fraction = ((lane - distance) / m.taper_m).clamp(0., 1.);
    fraction * fraction * (3. - 2. * fraction)
}

impl Vehicle {
    fn drive(&mut self, m: &Motion, gap: f32, ahead_speed: f32, lane: f32) {
        // Leave room for the desired headway plus the difference in braking
        // distances. Clamp travel to the actual gap even on a sudden red.
        let brake = m.braking_mps2;
        let reaction = brake * m.following_seconds;
        let safe =
            (reaction * reaction + ahead_speed * ahead_speed + 2. * brake * gap).sqrt() - reaction;
        let desired =
            if self.route == Route::Left && (-m.turn_exit_m..=lane).contains(&self.distance) {
                m.turn_mps
            } else {
                m.speed_mps
            };
        self.speed = (self.speed + m.accel_mps2 * DT)
            .min(desired)
            .min(safe)
            .max(0.);
        self.distance -= (self.speed * DT).min(gap);
        self.turn_fraction = turn_fraction(self.route, self.distance, lane, m);
        self.stopped_ticks = if self.speed < m.waiting_mps {
            self.stopped_ticks + 1
        } else {
            0
        };
    }
}
