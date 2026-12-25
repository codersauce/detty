//! Detect the terminal around a program: where the program runs, what shows it,
//! whether the person's screen is on this machine, and what the terminal can do.
//!
//! Every answer is a [`Fact`]: a value with its [`Certainty`], or the reason why
//! there is none, together with all [`Evidence`]. Missing evidence never means
//! "local".
//!
//! ```
//! use detty::{Detector, Overall};
//!
//! let report = Detector::new().detect();
//! let use_native_clipboard = report.locality.value() == Some(&Overall::Local);
//! # let _ = use_native_clipboard;
//! ```
//!
//! It runs on macOS, Linux and Windows. On Windows, parent processes, containers and
//! virtual machines are [`Answer::NotAsked`] for now, and with them the locality, except
//! after an ssh login.
//!
//! What a report can't know: when a local terminal is itself seen through VNC, a
//! remote desktop or a browser, it still counts as local.
//!
//! [`Detector::detect`] looks at the environment, the process tree and the operating
//! system, and asks tmux and Rex who is attached. [`Detector::ask_terminal`] asks
//! the terminal what it can do. What nobody was asked is [`Answer::NotAsked`].

#[cfg(not(any(unix, windows)))]
compile_error!("detty runs on macOS, Linux and Windows");

mod ancestry;
mod detector;
mod environment;
mod fact;
mod host;
mod identity;
pub mod json;
mod layers;
mod locality;
mod loopback;
mod multiplexers;
mod private;
mod probe;
mod programs;
mod quirks;
mod report;
mod screens;
pub mod system;
mod viewpoint;

pub use detector::Detector;
pub use fact::{Answer, Certainty, Evidence, Fact, Source, Stance};
pub use private::Private;
pub use probe::{Asked, Probe, Question, Reaction};
pub use report::{
    Capabilities, CellSize, Colors, Connection, Container, Host, Layer, Locality, Machine,
    Multiplexer, MultiplexerKind, Nearest, Overall, Passthrough, Report, Screen, Support, Terminal,
    TerminalKind, Transport,
};
pub use system::WindowSize;

/// Compiles the example in the README.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
