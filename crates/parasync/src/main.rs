fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    gpui_platform::application().with_assets(parasync::Assets).run(parasync::open);
}
