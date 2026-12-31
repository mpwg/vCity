// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;
use serde_json::{Value, json};

const CITY: &str = include_str!("../../assets/city.json");

fn plan() -> Value {
    serde_json::from_str(CITY).unwrap()
}

fn number(value: &Value) -> f32 {
    value.as_f64().unwrap() as f32
}

#[test]
fn the_water_fills_the_gap_between_banks_even_after_moving_the_north_bank() {
    let mut city = plan();
    city["world"]["river"]["north"] = json!(number(&city["world"]["river"]["north"]) - 1.);
    let world = &city["world"];
    let river = &world["river"];
    let width = 2. * number(&world["extent"][0]);
    let parts = build(&city.to_string()).unwrap();
    let mut slabs = parts
        .iter()
        .filter(|p| p.size[0] == width)
        .collect::<Vec<_>>();
    slabs.sort_by(|a, b| a.center[2].total_cmp(&b.center[2]));
    assert_eq!(slabs.len(), 3);
    for (i, face) in ["north", "south"].iter().enumerate() {
        let edge = number(&river[face]);
        assert_eq!(slabs[i].center[2] + slabs[i].size[2] / 2., edge);
        assert_eq!(slabs[i + 1].center[2] - slabs[i + 1].size[2] / 2., edge);
    }
    assert_eq!(
        slabs[1].center[1] + slabs[1].size[1] / 2.,
        number(&river["level"])
    );
}

#[test]
fn rejects_an_incompatible_package_before_placing_any_objects() {
    for (key, value) in [("units", json!("cm")), ("version", json!(0))] {
        let mut city = plan();
        city[key] = value;
        let error = build(&city.to_string()).unwrap_err();
        assert!(
            error.contains("city.json") && error.contains(key),
            "{error}"
        );
    }
}

#[test]
fn rejects_reversed_river_banks() {
    let mut city = plan();
    city["world"]["river"]["north"] = city["world"]["river"]["south"].clone();
    assert!(build(&city.to_string()).unwrap_err().contains("river"));
}

#[test]
fn the_seed_varies_only_the_small_details_of_the_water() {
    let water = |data: &Value| {
        let level = number(&data["world"]["river"]["level"]);
        build(&data.to_string())
            .unwrap()
            .into_iter()
            .filter(|p| p.center[1] == level)
            .collect::<Vec<_>>()
    };
    let mut city = plan();
    let first = water(&city);
    assert_eq!(first, water(&city));
    city["seed"] = json!(city["seed"].as_u64().unwrap() + 1);
    let next = water(&city);
    assert_ne!(first, next);
}

#[test]
fn invalid_surface_tint_points_to_its_source() {
    let mut city = plan();
    city["world"]["soil"] = json!("12345678");
    let error = build(&city.to_string()).unwrap_err();
    assert!(
        error.contains("city.json") && error.contains("12345678"),
        "{error}"
    );
}
