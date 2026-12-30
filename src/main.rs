#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
#[cfg(not(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64")
)))]
compile_error!("DeskFacet supports only macos-arm64 and win-amd64");
mod animation;
mod app;
mod click_effects;
#[cfg(debug_assertions)]
mod docs_demo;
mod editor;
mod effects;
mod hotkeys;
mod ime_indicator;
#[cfg(target_os = "macos")]
mod macos_permissions;
mod ocr_text;
mod ocr_worker;
mod overlay;
mod perf_probe;
mod pin;
mod quick_clip;
mod save;
mod settings;
mod task_toolbar;
mod ui;
mod updates;
mod window_pool;
pub fn is_docs_demo() -> bool {
    cfg!(debug_assertions) && std::env::args().any(|arg| arg == "--docs-demo")
}
fn main() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--ocr-worker")
    {
        if ocr_worker::run_from_stdio().is_err() {
            std::process::exit(1);
        }
        return;
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "DeskFacet=info,snip_platform=info".into()),
        )
        .init();
    let smoke_test = std::env::args().any(|arg| arg == "--smoke-test");
    let perf_test = std::env::args().any(|arg| arg == "--perf-test");
    let docs_test = is_docs_demo();
    #[cfg(target_os = "macos")]
    if std::env::current_exe().is_ok_and(|path| snip_platform::is_update_backup(&path)) {
        tracing::warn!("拒绝从升级备份启动，请打开应用程序中的 DeskFacet。");
        return;
    }
    use snip_core::config::instance::{self, StartError};
    let _instance = match instance::acquire(if docs_test {
        "docs.lock"
    } else if perf_test {
        "perf.lock"
    } else if smoke_test {
        "smoke.lock"
    } else {
        "lock"
    }) {
        Ok(guard) => guard,
        Err(StartError::AlreadyRunning) => {
            tracing::info!("DeskFacet 已在运行，请从系统托盘打开。");
            return;
        }
        #[cfg(target_os = "macos")]
        Err(StartError::LegacyRunning) => {
            tracing::warn!("旧版仍在运行，可能占用截图快捷键");
            snip_platform::warn_legacy_instance();
            return;
        }
        Err(StartError::Io(e)) => {
            tracing::error!("无法创建应用锁: {e}");
            return;
        }
    };
    let config_path = snip_core::config::Config::path();
    let panic_path = config_path.with_file_name("panic.log");
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        if let Some(parent) = panic_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(mut file) = std::fs::File::create(&panic_path) {
            let _ = writeln!(
                file,
                "{info}\n{}",
                std::backtrace::Backtrace::force_capture()
            );
        }
        previous_hook(info);
    }));
    let application = gpui_kit::application()
        .with_assets(ui::Assets)
        .with_quit_mode(gpui_kit::QuitMode::Explicit);
    application.on_reopen(app::open_settings);
    application.run(move |cx| {
        gpui_kit::init(cx);
        app::start(cx, smoke_test || perf_test || docs_test);
        #[cfg(target_os = "macos")]
        if !smoke_test && !perf_test && !docs_test {
            cx.defer(macos_permissions::on_launch);
        }
        if std::env::args().any(|arg| arg == "--permission-dialog-test") {
            app::send(cx, app::Event::ScreenPermissionDenied);
        }
        if smoke_test {
            app::smoke_test(cx);
        }
        if perf_test {
            perf_probe::run(cx);
        }
        #[cfg(debug_assertions)]
        if docs_test {
            docs_demo::run(cx);
        }
    });
}
