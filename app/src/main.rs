#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
#[cfg(feature = "demo")]
mod demo;
mod history;
mod home;
mod icons;
mod looks;
mod manage;
mod network;
mod overview;
mod picker;
mod prefs;
mod receive;
mod recent;
mod send;
mod session;
mod settings;
mod theme;
mod wallet;
mod widgets;
mod wizard;
mod words;

use std::time::Duration;

#[cfg(feature = "demo")]
use demo::start;

#[cfg(not(feature = "demo"))]
fn start(cc: &eframe::CreationContext, rt: tokio::runtime::Handle, home: std::path::PathBuf) -> Box<dyn eframe::App> {
    Box::new(app::App::new(cc, rt, home))
}

fn home() -> std::path::PathBuf {
    #[cfg(feature = "demo")]
    let found = demo::home();
    #[cfg(not(feature = "demo"))]
    let found = settings::home();

    found
}

#[cfg(not(unix))]
fn forbid_dumps() {}

#[cfg(unix)]
fn forbid_dumps() {
    use rustix::process::{Resource, Rlimit, setrlimit};
    let _ = setrlimit(Resource::Core, Rlimit { current: Some(0), maximum: Some(0) });
    #[cfg(target_os = "linux")]
    let _ = rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable);
}

fn main() -> eframe::Result {
    forbid_dumps();
    let home = home();
    let _ = hollow_core::vault::ensure_private_dir(&home);
    let _ = hollow_core::vault::ensure_private_dir(&hollow_core::wallet::wallet_dir(&home));

    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().thread_name("hollow").build().expect("tokio runtime");
    let handle = rt.handle().clone();
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Hollow")
            .with_app_id("hollow")
            .with_icon(icons::window())
            .with_decorations(!app::OWN_FRAME)
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size(app::LEAST),
        ..Default::default()
    };
    let res = eframe::run_native("Hollow", opts, Box::new(move |cc| Ok(start(cc, handle, home))));
    rt.shutdown_timeout(Duration::from_secs(2));

    res
}
