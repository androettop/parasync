//! MIDI drum kits.
//!
//! A platform backend reports connected devices and note-on messages through
//! a channel. [`MidiHub`] turns them into GPUI events; every hit keeps the
//! instant it arrived, so it is judged against the audio clock at that moment
//! and not when the UI got to it.

#[cfg(target_os = "android")]
mod android;
#[cfg(not(target_os = "android"))]
mod desktop;

use futures::channel::mpsc::{unbounded, UnboundedSender};
use futures::StreamExt;
use gpui::{App, AppContext, Context, Entity, EventEmitter, Global, Task};
use std::time::Instant;

/// A pad or pedal of the kit was hit.
#[derive(Debug, Clone, Copy)]
pub struct MidiHit {
    pub note: u8,
    pub at: Instant,
}

/// What a backend reports.
enum Message {
    Hit(MidiHit),
    Devices(Vec<String>),
}

/// Sending side handed to the platform backend.
#[derive(Clone)]
struct Sink(UnboundedSender<Message>);

impl Sink {
    /// Forwards a raw MIDI message; anything but a note-on is ignored.
    fn message(&self, bytes: &[u8]) {
        if let Some(on) = parasync_core::midi::parse(bytes) {
            let hit = MidiHit { note: on.note, at: Instant::now() };
            let _ = self.0.unbounded_send(Message::Hit(hit));
        }
    }

    fn devices(&self, names: Vec<String>) {
        let _ = self.0.unbounded_send(Message::Devices(names));
    }
}

pub struct MidiHub {
    devices: Vec<String>,
    last_hit: Option<MidiHit>,
    _task: Task<()>,
}

impl EventEmitter<MidiHit> for MidiHub {}

struct GlobalHub(Entity<MidiHub>);

impl Global for GlobalHub {}

impl MidiHub {
    /// Starts listening to MIDI devices. Call once at startup.
    pub fn init(cx: &mut App) {
        let (sender, mut receiver) = unbounded();
        let sink = Sink(sender);
        #[cfg(target_os = "android")]
        android::start(sink);
        #[cfg(not(target_os = "android"))]
        desktop::start(sink);

        let hub = cx.new(|cx: &mut Context<Self>| Self {
            devices: Vec::new(),
            last_hit: None,
            _task: cx.spawn(async move |this, cx| {
                while let Some(message) = receiver.next().await {
                    let alive = this.update(cx, |hub, cx| {
                        match message {
                            Message::Hit(hit) => {
                                hub.last_hit = Some(hit);
                                cx.emit(hit);
                            }
                            Message::Devices(devices) => hub.devices = devices,
                        }
                        cx.notify();
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            }),
        });
        cx.set_global(GlobalHub(hub));
    }

    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<GlobalHub>().0.clone()
    }

    /// Names of the connected input devices.
    pub fn devices(&self) -> &[String] {
        &self.devices
    }

    pub fn last_hit(&self) -> Option<MidiHit> {
        self.last_hit
    }
}
