//! Reports from real machines, played back without the machine.
//!
//! Each file in `tests/recorded` is one of them: what the system and the multiplexer
//! told, the terminal's own replies, and what detty has to say. Names, addresses and
//! IDs are replaced by invented ones. `docs/DESIGN.md` tells how to add one.

use std::{fs, path::Path};

use detty::{
    Detector, Probe, Report, WindowSize,
    json::{self, Privacy},
    system::{FakeSystem, Process},
};
use serde_json::{Map, Value};

#[test]
fn every_recorded_case_gets_the_right_answers() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/recorded");
    let mut wrong = Vec::new();
    let mut cases = 0;
    for file in fs::read_dir(folder).expect("the folder with the cases") {
        let path = file.expect("a file").path();
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let text = fs::read_to_string(&path).expect("a text file");
        let case: Value = serde_json::from_str(&text).unwrap_or_else(|why| panic!("{name}: {why}"));
        let said = answers(&play(&case));
        for (question, expected) in object(&case["expected"]) {
            let answer = said.get(question).unwrap_or(&Value::Null);
            if answer != expected {
                wrong.push(format!("{name}: {question} is {answer}, not {expected}"));
            }
        }
        cases += 1;
    }
    assert!(cases > 0, "no recorded cases");
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

fn play(case: &Value) -> Report {
    let mut report = Detector::with_system(system(case)).detect();
    let mut probe = Probe::new(&report);
    probe.feed(string(&case["replies"]).as_bytes());
    probe.finish(&mut report);
    report
}

fn system(case: &Value) -> FakeSystem {
    let mut system = match string(&case["system"]) {
        "linux" => FakeSystem::linux(),
        "macos" => FakeSystem::mac(),
        "windows" => FakeSystem::windows(),
        other => panic!("unknown system {other}"),
    };
    // Each is `[ID, parent, name, variables]`, and the first is this program.
    let processes = list(&case["processes"]);
    let own = number(&processes[0][0]);
    let id_of = |value: &Value| match number(value) {
        id if id == own => FakeSystem::PROCESS_ID,
        id => id,
    };
    for process in processes {
        let id = id_of(&process[0]);
        system = system.process(Process {
            id,
            parent: id_of(&process[1]),
            name: string(&process[2]).into(),
            executable: None,
        });
        for (name, value) in process.get(3).map(object).into_iter().flatten() {
            system = system.process_variable(id, name, string(value));
        }
    }
    for (name, value) in object(&case["variables"]) {
        system = system.variable(name, string(value));
    }
    for (path, contents) in object(&case["files"]) {
        system = system.file(path, string(contents));
    }
    for command in list(&case["commands"]) {
        let words: Vec<&str> = string(&command[0]).split(' ').collect();
        system = system.command(&words, Ok(string(&command[1])));
    }
    let size = |index: usize| number(&case["window"][index]).try_into().expect("a size");
    system.window_size(WindowSize {
        columns: size(0),
        rows: size(1),
        pixel_width: size(2),
        pixel_height: size(3),
    })
}

/// The answers of a report in the words that the cases use, such as `"yes (certain)"`.
fn answers(report: &Report) -> Map<String, Value> {
    let report = json::report(report, Privacy::Hide);
    let mut answers = Map::new();
    let mut add = |name: &str, fact: &Value| answers.insert(name.into(), in_words(fact).into());

    add("machine", &report["host"]["machine"]);
    add("locality", &report["locality"]);
    for (name, fact) in object(&report["capabilities"]) {
        add(name, fact);
    }
    let layers = |layers: &Value| -> Value {
        let name = |layer: &Value| in_words(layer.get("kind").unwrap_or(&layer["transport"]));
        list(layers).iter().map(name).collect()
    };
    let screens = list(&report["screens"]["value"]);
    answers.insert("inside".into(), layers(&report["inside"]));
    answers.insert(
        "screens".into(),
        screens
            .iter()
            .map(|screen| layers(&screen["path"]))
            .collect(),
    );
    answers
}

fn in_words(fact: &Value) -> String {
    let answer = string(&fact["answer"]);
    if answer != "known" {
        return answer.into();
    }
    let value = match &fact["value"] {
        Value::Bool(true) => "yes".into(),
        Value::Bool(false) => "no".into(),
        Value::String(text) => text.clone(),
        size if size.get("columns").is_some() => format!(
            "{}x{} cells, {}x{} pixels",
            size["columns"], size["rows"], size["pixel_width"], size["pixel_height"]
        ),
        size => format!("{}x{}", size["width"], size["height"]),
    };
    format!("{value} ({})", string(&fact["certainty"]))
}

fn object(value: &Value) -> &Map<String, Value> {
    value
        .as_object()
        .unwrap_or_else(|| panic!("an object, not {value}"))
}

/// Nothing is an empty list.
fn list(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn string(value: &Value) -> &str {
    value
        .as_str()
        .unwrap_or_else(|| panic!("a text, not {value}"))
}

fn number(value: &Value) -> u32 {
    let number = value.as_u64().and_then(|number| number.try_into().ok());
    number.unwrap_or_else(|| panic!("a number, not {value}"))
}
