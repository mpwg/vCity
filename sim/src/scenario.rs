// SPDX-License-Identifier: AGPL-3.0-or-later

use serde::Deserialize;

use super::{Limits, Plan, Route};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Scenario {
    version: u32,
    pub duration_seconds: u32,
    pub initial: Initial,
    pub limits: Limits,
    pub straight_seconds: u32,
    pub clearance_seconds: u32,
    pub motion: Motion,
    pub demand: Vec<Stream>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Initial {
    pub plan: Plan,
    pub budget: u32,
    pub south: Vec<Kind>,
    pub north: u32,
    pub east: u32,
    pub west: u32,
    pub bus_people: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Motion {
    pub approach_m: f32,
    pub exit_m: f32,
    pub taper_m: f32,
    pub car_m: f32,
    pub bus_m: f32,
    pub gap_m: f32,
    pub speed_mps: f32,
    pub turn_mps: f32,
    pub turn_exit_m: f32,
    pub accel_mps2: f32,
    pub braking_mps2: f32,
    pub following_seconds: f32,
    pub waiting_mps: f32,
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    Left,
    Straight,
    Bus,
    NorthSouth,
    EastWest,
    WestEast,
}

impl Kind {
    pub fn route(self) -> Route {
        match self {
            Self::Left => Route::Left,
            Self::Straight | Self::Bus => Route::Straight,
            Self::NorthSouth => Route::NorthSouth,
            Self::EastWest => Route::EastWest,
            Self::WestEast => Route::WestEast,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Stream {
    pub kind: Kind,
    pub start_ds: u32,
    pub headways_ds: Vec<u32>,
    pub people: Vec<u32>,
}

impl Scenario {
    pub fn parse(json: &str) -> Result<Self, String> {
        let scene: Self = serde_json::from_str(json).map_err(|e| format!("traffic.json: {e}"))?;
        scene.validate().map_err(|e| format!("traffic.json: {e}"))?;
        Ok(scene)
    }

    fn validate(&self) -> Result<(), &'static str> {
        if self.version != 1 {
            return Err("unsupported version");
        }
        let plan = self.initial.plan;
        let l = self.limits;
        if !(1..=86400).contains(&self.duration_seconds)
            || !(1..=self.duration_seconds).contains(&l.cycle)
            || self.straight_seconds == 0
            || self.clearance_seconds == 0
            || l.min_green == 0
            || !(l.min_green..=l.max_green).contains(&plan.green)
            || u64::from(self.straight_seconds)
                + 3 * u64::from(self.clearance_seconds)
                + u64::from(l.max_green)
                >= u64::from(l.cycle)
        {
            return Err("invalid duration or signal limits");
        }
        if plan.lane == 0
            || l.lane_step == 0
            || l.max_lane < plan.lane
            || !(l.max_lane - plan.lane).is_multiple_of(l.lane_step)
            || l.cost_per_step == 0
            || !(1..=self.duration_seconds).contains(&l.marking_seconds)
        {
            return Err("invalid lane or marking limits");
        }
        let m = &self.motion;
        if ![
            m.approach_m,
            m.exit_m,
            m.taper_m,
            m.car_m,
            m.bus_m,
            m.gap_m,
            m.speed_mps,
            m.turn_mps,
            m.turn_exit_m,
            m.accel_mps2,
            m.braking_mps2,
            m.following_seconds,
            m.waiting_mps,
        ]
        .iter()
        .all(|n| n.is_finite() && *n > 0.)
            || m.approach_m <= l.max_lane as f32
            || m.turn_exit_m >= m.exit_m
            || m.taper_m > plan.lane as f32
            || m.waiting_mps >= m.turn_mps.min(m.speed_mps)
        {
            return Err("invalid motion dimensions or speeds");
        }
        let initial = &self.initial;
        if initial
            .south
            .iter()
            .any(|k| !matches!(k, Kind::Left | Kind::Bus | Kind::Straight))
            || !(1..=200).contains(&initial.bus_people)
            || [initial.north, initial.east, initial.west]
                .into_iter()
                .any(|n| n > 1000)
        {
            return Err("invalid initial queue");
        }
        if self.demand.is_empty()
            || self.demand.len() > 16
            || self.demand.iter().any(|s| {
                s.headways_ds.is_empty()
                    || s.headways_ds.contains(&0)
                    || s.people.is_empty()
                    || s.people.iter().any(|p| !(1..=200).contains(p))
            })
        {
            return Err("invalid demand headways_ds or people");
        }
        Ok(())
    }
}
