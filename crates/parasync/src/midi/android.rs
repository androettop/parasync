//! Android backend: `MidiBridge.java` opens the devices with the Android MIDI
//! API and forwards their messages here.

use super::Sink;
use jni::objects::{JClass, JString};
use jni::EnvUnowned;
use std::sync::OnceLock;

static SINK: OnceLock<Sink> = OnceLock::new();

pub(super) fn start(sink: Sink) {
    let _ = SINK.set(sink);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_androettop_parasync_MidiBridge_nativeMessage<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    status: i32,
    data1: i32,
    data2: i32,
) {
    if let Some(sink) = SINK.get() {
        sink.message(&[status as u8, data1 as u8, data2 as u8]);
    }
}

/// `names` holds one device name per line.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_androettop_parasync_MidiBridge_nativeDevices<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    names: JString<'local>,
) {
    if let Some(sink) = SINK.get() {
        let names = names.to_string();
        sink.devices(names.lines().filter(|l| !l.is_empty()).map(str::to_string).collect());
    }
}
