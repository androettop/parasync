//! Desktop backend: every MIDI input port is opened and watched for changes.

use super::Sink;
use midir::{MidiInput, MidiInputConnection};
use std::collections::BTreeMap;
use std::time::Duration;

const CLIENT: &str = "ParaSync";
/// How often new or removed devices are noticed.
const RESCAN: Duration = Duration::from_secs(2);

pub(super) fn start(sink: Sink) {
    let spawned = std::thread::Builder::new().name("midi".into()).spawn(move || {
        let mut connections: BTreeMap<String, MidiInputConnection<()>> = BTreeMap::new();
        loop {
            let ports = match MidiInput::new(CLIENT) {
                Ok(input) => input.ports().iter().filter_map(|p| input.port_name(p).ok()).collect::<Vec<_>>(),
                Err(err) => {
                    log::warn!("MIDI is not available: {err}");
                    return;
                }
            };
            let before = connections.len();
            connections.retain(|name, _| ports.contains(name));
            let mut changed = connections.len() != before;
            for name in ports {
                if connections.contains_key(&name) || name.starts_with(CLIENT) {
                    continue;
                }
                if let Some(connection) = connect(&name, sink.clone()) {
                    connections.insert(name, connection);
                    changed = true;
                }
            }
            if changed {
                sink.devices(connections.keys().cloned().collect());
            }
            std::thread::sleep(RESCAN);
        }
    });
    if let Err(err) = spawned {
        log::warn!("could not start MIDI: {err}");
    }
}

fn connect(name: &str, sink: Sink) -> Option<MidiInputConnection<()>> {
    let input = MidiInput::new(CLIENT).ok()?;
    let port = input.ports().into_iter().find(|p| input.port_name(p).is_ok_and(|n| n == name))?;
    input
        .connect(&port, "parasync-in", move |_, bytes, _| sink.message(bytes), ())
        .inspect_err(|err| log::warn!("could not open MIDI device {name}: {err}"))
        .ok()
}
