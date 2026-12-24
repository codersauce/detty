//! `detty`: prints everything the library found, and why.

use std::{io::Write, process::ExitCode, time::Duration};

use detty::{Detector, json, json::Privacy};

mod text;

/// A person who runs the command prefers an answer to a quick one.
const ASKING_LIMIT: Duration = Duration::from_secs(5);

/// The terminal ends the wait itself with its last reply, except if it is silent.
const TERMINAL_LIMIT: Duration = Duration::from_secs(2);

const HELP: &str = "\
Shows where this program runs, what shows it, whether the screen is on this
machine, and what the terminal can do, with the evidence for each answer.

Usage: detty [--json] [--show-private] [--no-asking]

  --json          print JSON
  --show-private  show host names and addresses, which are hidden otherwise
  --no-asking     don't ask tmux, rex or the terminal
  --version       print the version
  --help          print this help

Set DETTY_LOCALITY to local, remote or mixed to override that answer.
";

fn main() -> ExitCode {
    let mut as_json = false;
    let mut privacy = Privacy::Hide;
    let mut asking = true;
    let detector = Detector::new().ask_multiplexers(Some(ASKING_LIMIT));
    for argument in std::env::args().skip(1) {
        match argument.as_str() {
            "--json" => as_json = true,
            "--show-private" => privacy = Privacy::Show,
            "--no-asking" => asking = false,
            "--version" | "-V" => return print(&format!("detty {}\n", env!("CARGO_PKG_VERSION"))),
            "--help" | "-h" => return print(HELP),
            _ => {
                eprintln!("detty: unknown argument {argument:?}\n\n{HELP}");
                return ExitCode::from(2);
            }
        }
    }

    let mut report = if asking {
        detector.detect()
    } else {
        detector.detect_quickly()
    };
    if asking {
        // What was typed meanwhile can't be given back to the shell.
        let asked = detector.ask_terminal(&mut report, TERMINAL_LIMIT);
        if let Some(error) = asked.failure {
            eprintln!("detty: the terminal couldn't be asked: {error}");
        }
    }
    if as_json {
        print(&format!("{:#}\n", json::report(&report, privacy)))
    } else {
        print(&text::report(&report, privacy))
    }
}

/// Unlike `println!`, doesn't panic when the reader closes the pipe early.
fn print(text: &str) -> ExitCode {
    match std::io::stdout().write_all(text.as_bytes()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
