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

#[test]
fn copies_follow_their_local_axis_and_keep_the_model_origin_when_scaled() {
    let mut city = plan();
    let x = number(&city["world"]["extent"][0]) / 2.;
    let z = number(&city["world"]["extent"][1]) / 2.;
    city["models"]["probe"] = json!([["box", [1, 2, 3], [2, 4, 6], "aabbcc"]]);
    city["rows"] = json!([["probe", [x, 0, z], 90, 2, 2, 5]]);
    let parts = build(&city.to_string()).unwrap();
    let probes = parts
        .iter()
        .filter(|p| p.color == 0xaabbcc)
        .collect::<Vec<_>>();
    assert_eq!(probes.len(), 2);
    assert_eq!(probes[0].center, [x + 6., 4., z - 2.]);
    assert_eq!(probes[1].center, [x + 6., 4., z - 7.]);
    assert_eq!(probes[1].size, [4., 8., 12.]);
    assert_eq!(probes[1].yaw, std::f32::consts::FRAC_PI_2);
}

#[test]
fn missing_models_are_identified_by_name() {
    let mut city = plan();
    city["sites"]["lost"] = json!([[[0, 0, 0], 0, 1]]);
    let error = build(&city.to_string()).unwrap_err();
    assert!(
        error.contains("city.json") && error.contains("lost"),
        "{error}"
    );
}

#[test]
fn negative_sizes_fail_before_upload() {
    let mut city = plan();
    city["models"]["invalid_square"] = json!([["box", [0, 0, 0], [1, -1, 1], "aabbcc"]]);
    let error = build(&city.to_string()).unwrap_err();
    assert!(error.contains("invalid_square"), "{error}");
}

#[test]
fn two_continuous_guardrails_and_deck_span_the_river() {
    let city = plan();
    let world = &city["world"];
    let river = &world["river"];
    let span = number(&river["south"]) - number(&river["north"]);
    let middle = number(&river["north"]) + span / 2.;
    let half_width = number(&world["street_limits"][0]);
    let ground = number(&world["ground"]);
    let parts = build(CITY).unwrap();
    let spans = parts
        .iter()
        .filter(|p| p.center[2] == middle && p.size[2] >= span)
        .collect::<Vec<_>>();
    assert!(
        spans
            .iter()
            .any(|p| p.size[0] == 2. * half_width && p.center[1] + p.size[1] / 2. <= ground)
    );
    for side in [-1., 1.] {
        assert!(spans.iter().any(|p| p.center[0] * side > half_width * 0.95
            && p.center[0].abs() < half_width
            && p.center[1] > 0.));
    }
}

#[test]
fn a_row_of_houses_changes_with_the_number_of_upper_floors() {
    let mut city = plan();
    city["blocks"] = json!([city["blocks"][0]]);
    city["blocks"][0][6] = json!(["wheat"]);
    let roof = |data: &Value| {
        let start = number(&data["blocks"][0][0][0]);
        let length = number(&data["blocks"][0][2]);
        let z = number(&data["blocks"][0][0][2]);
        build(&data.to_string())
            .unwrap()
            .into_iter()
            .filter(|p| {
                p.kind == Kind::Roof
                    && p.center[2] == z
                    && p.center[0] > start
                    && p.center[0] < start + length
            })
            .map(|p| p.center[1])
            .collect::<Vec<_>>()
    };
    let original = roof(&city);
    assert_eq!(
        original.len() as u64,
        city["blocks"][0][4].as_u64().unwrap()
    );
    let height = number(&city["architecture"]["floor"]);
    let wheat = &mut city["architecture"]["styles"]["wheat"];
    wheat[4] = json!(wheat[4].as_u64().unwrap() + 1);
    let raised = roof(&city);
    assert_eq!(original.len(), raised.len());
    for (low, high) in original.iter().zip(raised) {
        assert!((high - low - height).abs() < 0.001);
    }
}

#[test]
fn reject_invalid_facade_spacing() {
    let mut city = plan();
    city["architecture"]["bay"] = json!(0);
    assert!(build(&city.to_string()).unwrap_err().contains("bay"));
}

#[test]
fn houses_do_not_intrude_on_the_intersection() {
    let mut city = plan();
    city["blocks"][0][0][2] = json!(0);
    let error = build(&city.to_string()).unwrap_err();
    assert!(
        error.contains("block") && error.contains("street"),
        "{error}"
    );
}

#[test]
fn the_district_fills_each_quadrant_within_the_static_instance_budget() {
    let parts = build(CITY).unwrap();
    let city = plan();
    let [x, z] = [
        number(&city["world"]["extent"][0]),
        number(&city["world"]["extent"][1]),
    ];
    for u in [-1., 1.] {
        for v in [-1., 1.] {
            assert!(parts.iter().any(|p| p.kind == Kind::Roof
                && p.center[0] * u > x / 2.
                && p.center[2] * v > z / 2.));
        }
    }
    assert!(parts.len() <= 35_000, "{} instances", parts.len());
    println!("{} static instances", parts.len());
}

#[test]
fn the_ground_floors_of_adjacent_blocks_do_not_overlap() {
    let city = plan();
    let height = number(&city["architecture"]["retail"]);
    let houses = build(CITY)
        .unwrap()
        .into_iter()
        .filter(|p| p.kind == Kind::Box && p.size[1] == height && p.center[1] == height / 2.)
        .map(|p| {
            let [w, _, d] = p.size;
            let (s, c) = p.yaw.sin_cos();
            (
                p.center,
                (w * c.abs() + d * s.abs()) / 2.,
                (w * s.abs() + d * c.abs()) / 2.,
            )
        })
        .collect::<Vec<_>>();
    assert!(!houses.is_empty());
    for (i, (a, ax, az)) in houses.iter().enumerate() {
        for (b, bx, bz) in &houses[i + 1..] {
            assert!(
                (a[0] - b[0]).abs() >= ax + bx || (a[2] - b[2]).abs() >= az + bz,
                "buildings at {a:?} and {b:?} intersect"
            );
        }
    }
}

#[test]
fn the_silhouette_has_a_landmark_higher_than_the_surrounding_roofs() {
    let parts = build(CITY).unwrap();
    let top = |p: &Part| p.center[1] + p.size[1] / 2.;
    let ridge = parts
        .iter()
        .filter(|p| p.kind == Kind::Roof)
        .map(top)
        .fold(0., f32::max);
    assert!(
        parts
            .iter()
            .any(|p| p.kind == Kind::Pyramid && top(p) > ridge * 1.35)
    );
}

#[test]
fn the_avenues_remain_clear_of_tree_crowns() {
    let city = plan();
    let limits = &city["world"]["street_limits"];
    let parts = build(CITY).unwrap();
    let trees = parts.iter().filter(|p| {
        p.kind == Kind::Sphere
            && p.center[1] > number(&city["architecture"]["floor"])
            && p.size[1] > number(&city["architecture"]["floor"])
    });
    assert!(trees.clone().count() > 0);
    for tree in trees {
        let radius = tree.size[0].max(tree.size[2]) / 2.;
        assert!(
            tree.center[0].abs() - radius >= number(&limits[0])
                && tree.center[2].abs() - radius >= number(&limits[1]),
            "intrusion at {:?}",
            tree.center
        );
    }
}

#[test]
fn rejects_coordinates_that_overflow_the_renderers_float_format() {
    let mut city = plan();
    city["world"]["extent"][0] = json!(1e50);
    let result = build(&city.to_string());
    assert!(result.is_err(), "width overflows a 32-bit position");
}

#[test]
fn rejects_missing_style_references_even_in_a_short_block() {
    let mut city = plan();
    city["blocks"][0][4] = json!(1);
    city["blocks"][0][6] = json!(["wheat", "missing_style"]);
    let error = build(&city.to_string()).expect_err("broken style reference");
    assert!(error.contains("missing_style"));
}

#[test]
fn rejects_empty_or_zero_spacing_rows_instead_of_stacking_duplicates() {
    for index in [4, 5] {
        let mut city = plan();
        city["rows"][0][index] = json!(0);
        let error = build(&city.to_string()).expect_err("invalid model row");
        assert!(error.contains("row"));
    }
}
