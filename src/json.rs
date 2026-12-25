//! The report as JSON.
//!
//! Written by hand, so that renaming a field in Rust can't change the format.
//! `schema` goes up when something is renamed or removed.

use serde_json::{Value, json};

use crate::{
    fact::{Answer, Fact},
    private::Private,
    report::{Capabilities, Host, Layer, Multiplexer, Report, Screen, Support},
    system::Platform,
};

/// The version of the format.
pub const SCHEMA: u32 = 1;

/// Whether private values, such as host names and addresses, are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Privacy {
    /// They are replaced by `<hidden>`.
    #[default]
    Hide,
    /// They are shown.
    Show,
}

impl Privacy {
    /// The text to show for a private value.
    #[must_use]
    pub fn show<T: ToString>(self, value: &Private<T>) -> String {
        match self {
            Self::Hide => value.to_string(),
            Self::Show => value.reveal().to_string(),
        }
    }
}

/// Converts a report.
#[must_use]
pub fn report(report: &Report, privacy: Privacy) -> Value {
    json!({
        "schema": SCHEMA,
        "detty": env!("CARGO_PKG_VERSION"),
        "host": host(&report.host, privacy),
        "inside": report.inside.iter().map(multiplexer).collect::<Vec<_>>(),
        "screens": fact(&report.screens, |screens| {
            screens.iter().map(|one| screen(one, privacy)).collect()
        }),
        "locality": text(&report.locality),
        "capabilities": capabilities(&report.capabilities),
    })
}

fn host(host: &Host, privacy: Privacy) -> Value {
    json!({
        "platform": match host.platform {
            Platform::Linux => "linux",
            Platform::MacOs => "macos",
            Platform::Windows => "windows",
            Platform::Other => "other",
        },
        "name": fact(&host.name, |name| privacy.show(name).into()),
        "container": text(&host.container),
        "machine": text(&host.machine),
    })
}

fn screen(screen: &Screen, privacy: Privacy) -> Value {
    json!({
        "path": screen.path.iter().map(|one| layer(one, privacy)).collect::<Vec<_>>(),
        "locality": text(&screen.locality),
        "shares_files": fact(&screen.shares_files, |shares| (*shares).into()),
    })
}

fn layer(layer: &Layer, privacy: Privacy) -> Value {
    match layer {
        Layer::Multiplexer(inner) => multiplexer(inner),
        Layer::Connection(connection) => json!({
            "layer": "connection",
            "transport": text(&connection.transport),
            "peer": fact(&connection.peer, |peer| privacy.show(peer).into()),
            "peer_name": fact(&connection.peer_name, |name| privacy.show(name).into()),
        }),
        Layer::Terminal(terminal) => json!({
            "layer": "terminal",
            "kind": text(&terminal.kind),
            "version": text(&terminal.version),
        }),
    }
}

fn multiplexer(multiplexer: &Multiplexer) -> Value {
    json!({
        "layer": "multiplexer",
        "kind": text(&multiplexer.kind),
        "version": text(&multiplexer.version),
        "passthrough": text(&multiplexer.passthrough),
    })
}

fn capabilities(capabilities: &Capabilities) -> Value {
    let support = |one: &Fact<Support>| fact(one, |support| (*support == Support::Yes).into());
    json!({
        "colors": text(&capabilities.colors),
        "window": fact(&capabilities.window, |size| json!({
            "columns": size.columns,
            "rows": size.rows,
            "pixel_width": size.pixel_width,
            "pixel_height": size.pixel_height,
        })),
        "cell": fact(&capabilities.cell, |cell| json!({
            "width": cell.width,
            "height": cell.height,
        })),
        "kitty_graphics": support(&capabilities.kitty_graphics),
        "kitty_placeholders": support(&capabilities.kitty_placeholders),
        "kitty_through_tmux": support(&capabilities.kitty_through_tmux),
        "iterm2_images": support(&capabilities.iterm2_images),
        "sixel": support(&capabilities.sixel),
        "kitty_keyboard": support(&capabilities.kitty_keyboard),
        "clipboard": support(&capabilities.clipboard),
        "hyperlinks": support(&capabilities.hyperlinks),
        "synchronized_output": support(&capabilities.synchronized_output),
    })
}

fn text<T: ToString>(one: &Fact<T>) -> Value {
    fact(one, |value| value.to_string().into())
}

fn fact<T>(fact: &Fact<T>, value: impl FnOnce(&T) -> Value) -> Value {
    let mut object = match fact.answer() {
        Answer::Known {
            value: known,
            certainty,
        } => json!({
            "answer": "known",
            "value": value(known),
            "certainty": certainty.as_str(),
        }),
        Answer::Unknown { why } => json!({ "answer": "unknown", "why": why }),
        Answer::NotInTime { why } => json!({ "answer": "not in time", "why": why }),
        Answer::NotAsked { why } => json!({ "answer": "not asked", "why": why }),
    };
    object["evidence"] = fact
        .evidence()
        .iter()
        .map(|evidence| {
            json!({
                "source": evidence.source.as_str(),
                "observation": evidence.observation,
                "stance": evidence.stance.as_str(),
            })
        })
        .collect();
    object
}
