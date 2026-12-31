// SPDX-License-Identifier: AGPL-3.0-or-later

use super::*;

const SCENE: &str = include_str!("../../assets/traffic.json");

fn start() -> Sim {
    Sim::new(SCENE).expect("playable Altstadtbrücke")
}

fn advance(sim: &mut Sim, seconds: u32) {
    for _ in 0..seconds * 10 {
        sim.tick();
    }
}

#[test]
fn the_first_bus_loses_a_green_to_the_left_queue() {
    let mut sim = start();
    let bus = *sim.vehicles().find(|v| v.bus).unwrap();
    assert!(bus.people > 1);
    assert_eq!(bus.route, Route::Straight);
    assert!(sim.vehicles().any(|v| {
        v.route == Route::Left
            && v.distance < bus.distance
            && v.distance >= sim.active().lane as f32
    }));
    assert!(sim.lights().straight);
    advance(&mut sim, 5);
    assert!(sim.lights().straight);
    let same_bus = sim.vehicles().find(|v| v.id == bus.id).unwrap();
    assert_eq!(same_bus.distance, bus.distance);
    assert!(sim.stats().bus_waiting >= bus.people);
    assert!((sim.bus_delay() - 5.).abs() < DT);
}

#[test]
fn changing_the_loaded_start_queue_changes_the_blockage() {
    let mut scene: serde_json::Value = serde_json::from_str(SCENE).unwrap();
    scene["initial"]["south"] = serde_json::json!(["bus"]);
    let mut sim = Sim::new(&scene.to_string()).unwrap();
    let first = sim.vehicles().find(|v| v.bus).unwrap().id;
    advance(&mut sim, 3);
    assert!(sim.vehicles().any(|v| v.id == first && v.distance < 0.));
}

#[test]
fn rejects_broken_assets_before_ticking() {
    for (field, invalid) in [
        ("/version", serde_json::json!(0)),
        ("/motion/gap_m", serde_json::json!(-1)),
        ("/motion/turn_exit_m", serde_json::json!(0)),
        ("/demand/0/headways_ds/0", serde_json::json!(0)),
        ("/demand", serde_json::json!([])),
    ] {
        let mut scene: serde_json::Value = serde_json::from_str(SCENE).unwrap();
        *scene.pointer_mut(field).unwrap() = invalid;
        let err = Sim::new(&scene.to_string()).err().unwrap();
        assert!(err.contains("traffic.json"), "{err}");
    }
}

#[test]
fn more_left_green_replaces_cross_green_starting_next_cycle() {
    let mut baseline = start();
    let mut changed = baseline.clone();
    let mut plan = changed.plan();
    let old_cross = changed.cross_green(plan);
    plan.green += 4;
    changed.apply(plan).unwrap();
    assert_eq!(changed.plan(), plan);
    assert_eq!(changed.cross_green(plan), old_cross - 4);
    let ticks = changed.limits().cycle * 10;
    for _ in 0..ticks {
        assert_eq!(changed.active(), baseline.active());
        assert_eq!(changed.lights(), baseline.lights());
        baseline.tick();
        changed.tick();
    }
    assert_eq!(changed.active(), plan);
    let mut left = 0;
    let mut cross = 0;
    for _ in 0..ticks {
        let signal = changed.lights();
        assert_eq!(signal.straight, baseline.lights().straight);
        assert!(signal.remaining > 0.);
        assert!(
            [signal.left, signal.cross, signal.straight]
                .into_iter()
                .filter(|v| *v)
                .count()
                <= 1
        );
        left += u32::from(signal.left);
        cross += u32::from(signal.cross);
        baseline.tick();
        changed.tick();
    }
    assert_eq!(left, plan.green * 10);
    assert_eq!(cross, (old_cross - 4) * 10);
}

#[test]
fn lane_extension_charges_only_the_new_meters_and_keeps_cars_out_of_the_worksite() {
    let mut sim = start();
    let original = sim.plan();
    let before = sim.budget();
    let limits = sim.limits();
    let plan = Plan {
        lane: original.lane + 2 * limits.lane_step,
        ..original
    };
    assert_eq!(sim.cost(plan), Ok(2 * limits.cost_per_step));
    sim.apply(plan).unwrap();
    assert_eq!(sim.works(), Works::Clearing);
    let after = before - 2 * limits.cost_per_step;
    assert_eq!(sim.budget(), after);
    sim.apply(plan).unwrap();
    assert_eq!(sim.budget(), after);
    assert!(
        sim.apply(Plan {
            lane: limits.max_lane,
            ..plan
        })
        .is_err()
    );

    let mut marking_ticks = 0;
    for _ in 0..2 * limits.cycle * 10 {
        match sim.works() {
            Works::None => break,
            Works::Clearing => assert_eq!(marking_ticks, 0),
            Works::Marking(remaining) => {
                assert!(remaining > 0.);
                for v in sim
                    .vehicles()
                    .filter(|v| matches!(v.route, Route::Left | Route::Straight))
                {
                    assert!(
                        v.distance >= plan.lane as f32
                            || v.distance + v.length <= original.lane as f32,
                        "{v:?}"
                    );
                }
                marking_ticks += 1;
            }
        }
        assert_eq!(sim.active(), original);
        sim.tick();
    }
    assert_eq!(marking_ticks, limits.marking_seconds * 10);
    assert_eq!(sim.active(), plan);
    assert_eq!(sim.works(), Works::None);
    assert_eq!(
        sim.cost(Plan {
            lane: limits.max_lane,
            ..plan
        }),
        Ok(2 * limits.cost_per_step)
    );
    assert!(sim.apply(original).is_err());
}

#[test]
fn invalid_plans_leave_budget_and_signals_untouched() {
    let mut sim = start();
    let original = sim.plan();
    let budget = sim.budget();
    for invalid in [
        Plan {
            green: 0,
            ..original
        },
        Plan {
            green: sim.limits().max_green + 1,
            ..original
        },
        Plan {
            lane: original.lane + 1,
            ..original
        },
        Plan {
            lane: sim.limits().max_lane + 1,
            ..original
        },
    ] {
        assert!(sim.cost(invalid).is_err());
        assert!(sim.apply(invalid).is_err());
        assert_eq!(sim.plan(), original);
        assert_eq!(sim.budget(), budget);
        assert_eq!(sim.works(), Works::None);
    }
}

fn run(mut sim: Sim, plan: Plan) -> Stats {
    sim.apply(plan).unwrap();
    let started = std::time::Instant::now();
    for _ in 0..18_000 {
        sim.tick();
    }
    let stats = sim.stats();
    eprintln!("{plan:?} ⇒ {stats:?} ({:?})", started.elapsed());
    assert_eq!(sim.seconds(), 1800.);
    assert!(sim.finished());
    assert!(stats.waiting <= stats.traveling);
    assert_eq!(
        stats.traveling,
        sim.vehicles().map(|v| v.people).sum::<u32>()
    );
    sim.tick();
    assert_eq!(sim.seconds(), 1800.);
    assert_eq!(sim.stats(), stats);
    stats
}

#[test]
fn the_four_runs_serve_the_same_people_but_trade_bus_access_for_cross_traffic() {
    let sim = start();
    let plan = sim.plan();
    let longer = Plan {
        lane: sim.limits().max_lane,
        ..plan
    };
    let greener = Plan {
        green: plan.green + 4,
        ..plan
    };
    let both = Plan {
        lane: longer.lane,
        ..greener
    };
    let baseline = run(sim.clone(), plan);
    let signal = run(sim.clone(), greener);
    let lane = run(sim.clone(), longer);
    let combined = run(sim.clone(), both);
    for scenario in [signal, lane, combined] {
        assert_eq!(
            baseline.arrived + baseline.traveling,
            scenario.arrived + scenario.traveling
        );
        assert!(scenario.arrived > baseline.arrived, "{scenario:?}");
        assert!(scenario.bus_arrived > baseline.bus_arrived);
    }
    assert!(signal.cross_arrived < baseline.cross_arrived);
    assert_eq!(lane.cross_arrived, baseline.cross_arrived);
    assert_eq!(run(start(), both), combined);
}

#[test]
fn a_mid_cycle_copy_repeats_every_vehicle_after_marking() {
    let mut sim = start();
    advance(&mut sim, 5);
    sim.apply(Plan {
        lane: sim.limits().max_lane,
        ..sim.plan()
    })
    .unwrap();
    let mut copy = sim.clone();
    advance(&mut sim, 180);
    advance(&mut copy, 180);
    assert_eq!(copy.stats(), sim.stats());
    assert!(copy.vehicles().eq(sim.vehicles()));
}

#[test]
fn no_overlap_or_missing_cars_while_traffic_passes_the_split() {
    let mut sim = start();
    let mut last = std::collections::BTreeMap::<u32, Vehicle>::new();
    let mut previous_arrivals = 0;
    let mut lights = sim.lights();
    for tick in 0..3500 {
        if tick == 1035 {
            sim.apply(Plan {
                lane: sim.limits().max_lane,
                ..sim.plan()
            })
            .unwrap();
        }
        let stats = sim.stats();
        let mut passing = std::collections::BTreeMap::new();
        for vehicle in sim.vehicles() {
            if let Some(prior) = last.remove(&vehicle.id) {
                assert!(vehicle.distance <= prior.distance);
                if prior.distance >= 0. && vehicle.distance < 0. {
                    assert!(match vehicle.route {
                        Route::Straight | Route::NorthSouth => lights.straight,
                        Route::Left => lights.left,
                        Route::EastWest | Route::WestEast => lights.cross,
                    });
                }
            }
            for leader in passing
                .values()
                .filter(|v: &&Vehicle| v.route == vehicle.route)
            {
                assert!(leader.distance + leader.length <= vehicle.distance);
            }
            passing.insert(vehicle.id, *vehicle);
        }
        assert_eq!(
            stats.arrived - previous_arrivals,
            last.values().map(|v| v.people).sum::<u32>()
        );
        previous_arrivals = stats.arrived;
        last = passing;
        for v in sim
            .vehicles()
            .filter(|v| v.route == Route::Left && v.distance > 0.)
        {
            for other in sim.vehicles().filter(|v| v.route == Route::Straight) {
                if v.distance < other.distance + other.length
                    && other.distance < v.distance + v.length
                {
                    assert!(
                        v.turn_fraction > 0.6,
                        "lateral collision at t={} {v:?} and {other:?}",
                        sim.seconds()
                    );
                }
            }
        }
        lights = sim.lights();
        sim.tick();
    }
}

#[test]
fn left_turners_rejoin_the_westbound_stream_without_getting_rear_ended() {
    let mut sim = start();
    let mut seen = false;
    for _ in 0..3500 {
        sim.tick();
        let beyond_turn = -sim.scene.motion.exit_m * 0.5;
        for v in sim
            .vehicles()
            .filter(|v| v.route == Route::Left && v.distance < beyond_turn)
        {
            for other in sim
                .vehicles()
                .filter(|v| v.route == Route::EastWest && v.distance < beyond_turn)
            {
                seen = true;
                assert!(
                    v.speed > sim.scene.motion.turn_mps,
                    "turner still crawling in westbound traffic"
                );
                assert!(
                    (v.distance - other.distance).abs() >= v.length + sim.scene.motion.gap_m,
                    "at t={} {v:?} {other:?}",
                    sim.seconds()
                );
            }
        }
    }
    assert!(seen);
}

#[test]
fn an_unaffordable_extension_is_rejected_even_with_a_valid_signal_change() {
    let mut scene: serde_json::Value = serde_json::from_str(SCENE).unwrap();
    scene["initial"]["budget"] = serde_json::json!(0);
    let mut sim = Sim::new(&scene.to_string()).unwrap();
    let initial = sim.active();
    let plan = Plan {
        green: initial.green + 1,
        lane: sim.limits().max_lane,
    };
    assert!(sim.cost(plan).is_err());
    assert!(sim.apply(plan).is_err());
    assert_eq!(sim.plan(), initial);
    assert_eq!(sim.budget(), 0);
    sim.apply(Plan {
        lane: initial.lane,
        ..plan
    })
    .unwrap();
}

#[test]
fn the_old_taper_must_empty_before_its_markings_move() {
    let mut scene: serde_json::Value = serde_json::from_str(SCENE).unwrap();
    scene["initial"]["south"]
        .as_array_mut()
        .unwrap()
        .truncate(7);
    let mut sim = Sim::new(&scene.to_string()).unwrap();
    let partial = *sim
        .vehicles()
        .find(|v| v.turn_fraction > 0. && v.turn_fraction < 1.)
        .unwrap();
    sim.apply(Plan {
        lane: sim.limits().max_lane,
        ..sim.plan()
    })
    .unwrap();
    let elapsed = sim.limits().marking_seconds + 1;
    advance(&mut sim, elapsed);
    let still_waiting = sim.vehicles().find(|v| v.id == partial.id).unwrap();
    assert_eq!(partial.distance, still_waiting.distance);
    assert_eq!(partial.turn_fraction, still_waiting.turn_fraction);
    assert_eq!(sim.works(), Works::Clearing);
}
