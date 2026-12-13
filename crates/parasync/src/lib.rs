//! ParaSync: a drum chart player built with GPUI.

mod assets;
mod i18n;
mod midi;
mod platform;
mod state;
mod theme;
mod ui;
mod views;

use gpui::{px, size, App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions};

/// Registers fonts and key bindings and opens the main window.
pub fn open(cx: &mut App) {
    assets::load_fonts(cx);
    ui::text_input::bind_keys(cx);
    views::player::bind_keys(cx);
    views::calibration::bind_keys(cx);
    midi::MidiHub::init(cx);

    let bounds = Bounds::centered(None, size(px(1100.), px(760.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions { title: Some("ParaSync".into()), ..Default::default() }),
        window_min_size: Some(size(px(360.), px(480.))),
        app_id: Some("parasync".into()),
        ..Default::default()
    };
    if let Err(err) = cx.open_window(options, |window, cx| cx.new(|cx| views::root::Root::new(window, cx))) {
        log::error!("could not open the window: {err:#}");
        return;
    }
    cx.activate(true);
}

pub use assets::Assets;

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: android_activity::AndroidApp) {
    use gpui_mobile::android::jni;
    android_logger::init_once(
        android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("parasync"),
    );
    jni::install_panic_hook();
    let _platform = jni::init_platform(&app);
    let shared = jni::shared_platform().expect("android platform");
    gpui::Application::with_platform(shared.into_rc()).with_assets(Assets).run(open);
}
