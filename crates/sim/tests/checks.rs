//! The check scripts as cargo tests (GAM318): what the old check_client / check_menu scripts asked
//! of a running game, asked of the headless game with no place built: the test course passes for
//! every kind, the game API stages a run on an empty frame and answers observe and debug, and
//! scripted presses reach the player.

use serde_json::Value;

fn init() {
    map::defs::init(&map::defs::test_root());
}

#[test]
fn the_course_passes() {
    init();
    let mut lines = vec![];
    assert!(sim::replay::course::run(&mut lines).unwrap(), "{}", lines.join("\n"));
}

#[test]
fn the_api_stages_steps_and_observes() {
    init();
    let map = map::schema::Map::default();
    let spec = serde_json::json!({
        "start": "2024-06-21 12:00:00",
        "seed": 1,
        "bare": true,
        "player": {"kind": "red_fox", "at": [0.0, 0.0], "age": 3.0, "name": "player"}
    });
    let input = format!(
        "{}\n{}\n{}\n{}\n",
        serde_json::json!({"op": "stage", "spec": spec}),
        serde_json::json!({"op": "step", "ticks": 20, "commands": ["steer 1 0 walk"]}),
        serde_json::json!({"op": "observe"}),
        serde_json::json!({"op": "debug"}),
    );
    let mut out = vec![];
    sim::replay::api::serve(&map, &Default::default(), input.as_bytes(), &mut out).unwrap();
    let lines: Vec<Value> = String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), 4);
    assert!(lines.iter().all(|l| l["ok"] == true), "{lines:?}");
    let bodies = lines[2]["bodies"].as_array().unwrap();
    assert_eq!(bodies.len(), 1, "the player alone");
    assert!(bodies[0]["p"][0].as_f64().unwrap() > 0.0, "the player walked east");
    assert!(lines[3]["player"].is_number());
}
