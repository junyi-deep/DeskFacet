//! Request from the newly installed bundle. The installer and the old process
//! have different identities and must never ask for access on its behalf.
use crate::app::{self, Runtime};
use gpui_kit::*;
use snip_core::{config::Config, ime::IndicatorPosition};
use std::{fs, path::Path, time::Duration};

const AX_SETTINGS: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn needs_caret_or_paste(config: &Config) -> bool {
    (config.ime.enabled && config.ime.position != IndicatorPosition::Pointer)
        || (config.quick_clip.enabled && config.quick_clip.auto_paste)
}

#[derive(Debug, PartialEq)]
struct Upgrade {
    screen_reset: bool,
    restore_ax: bool,
}

fn upgrade<'a>(args: impl Iterator<Item = &'a str>, config: &Config) -> Option<Upgrade> {
    let mut screen_reset = None;
    let mut restore_ax = None;
    for arg in args {
        match arg {
            "--screen-capture-reset=done" => screen_reset = Some(true),
            "--screen-capture-reset=failed" => screen_reset = Some(false),
            "--accessibility-reset=done" | "--accessibility-reset=failed" => {
                restore_ax = Some(true)
            }
            "--accessibility-reset=skipped" => restore_ax = Some(false),
            _ => {}
        }
    }
    Some(Upgrade {
        screen_reset: screen_reset?,
        // Installers through 0.1.10 only passed the screen flag.
        restore_ax: restore_ax.unwrap_or_else(|| needs_caret_or_paste(config)),
    })
}

fn pending_path() -> std::path::PathBuf {
    Config::path().with_extension("pending-accessibility")
}

// A system-requested restart can interrupt the first step. Consume this
// version-scoped marker once, even if the user declines the second permission.
fn take_pending(path: &Path) -> bool {
    let Ok(version) = fs::read_to_string(path) else {
        return false;
    };
    fs::remove_file(path).is_ok() && version == VERSION
}

pub(crate) fn on_launch(cx: &mut App) {
    let args: Vec<_> = std::env::args_os().collect();
    let update = upgrade(
        args.iter().filter_map(|s| s.to_str()),
        &cx.global::<Runtime>().config,
    );
    let pending = take_pending(&pending_path());
    if let Some(update) = update {
        if !update.screen_reset {
            tracing::warn!("旧录屏权限清理失败，将通过当前应用申请");
        }
        let ax = update.restore_ax && !snip_platform::accessibility_permission();
        request_screen(true, ax, cx);
    } else if pending && snip_platform::screen_permission() {
        request_accessibility(cx);
    }
}

pub(crate) fn screen_settings(cx: &mut App) {
    request_screen(false, false, cx);
}

fn request_screen(upgrade: bool, follow_ax: bool, cx: &mut App) {
    if cx.global::<Runtime>().permission_prompt {
        return;
    }
    cx.global_mut::<Runtime>().permission_prompt = true;
    let pending = pending_path();
    let saved = follow_ax
        && fs::write(&pending, VERSION)
            .map_err(|e| {
                tracing::warn!("无法保存辅助功能引导进度: {e}");
            })
            .is_ok();
    cx.spawn(async move |cx| {
        let granted = smol::unblock(|| {
            snip_platform::screen_permission() || snip_platform::request_screen_permission()
        })
        .await;
        cx.update(|cx| finish_screen(upgrade, granted, cx));
        if !follow_ax {
            return;
        }
        // Avoid switching panes before the user enables recording. A manual AX
        // request consumes the marker and stops this one-shot follow-up.
        for _ in 0..120 {
            if saved && !pending.exists() {
                break;
            }
            if (granted || snip_platform::screen_permission())
                && !cx.update(|cx| cx.global::<Runtime>().permission_prompt)
            {
                cx.update(request_accessibility);
                break;
            }
            cx.background_executor().timer(Duration::from_secs(1)).await;
        }
    })
    .detach();
}

fn finish_screen(upgrade: bool, granted: bool, cx: &mut App) {
    cx.global_mut::<Runtime>().permission_prompt = false;
    if !granted {
        app::status(
            cx,
            "请开启 DeskFacet 的屏幕录制权限，按系统提示重新打开应用。列表缺失时可用 + 添加当前应用。",
        );
    }
    if (!upgrade || !granted)
        && let Some(url) = snip_platform::screen_permission_settings_url()
    {
        cx.open_url(url);
    }
}

pub(crate) fn request_accessibility(cx: &mut App) {
    let _ = take_pending(&pending_path());
    if snip_platform::accessibility_permission()
        || snip_platform::request_accessibility_permission()
    {
        app::status(cx, "辅助功能已授权");
        return;
    }
    app::status(
        cx,
        "请在「辅助功能」中开启 DeskFacet。若旧开关已开启仍不可用，请移除旧条目并重新添加当前应用。",
    );
    cx.open_url(AX_SETTINGS);
}

#[cfg(test)]
mod tests {
    use super::{Config, IndicatorPosition, Upgrade, VERSION, fs, take_pending, upgrade};

    #[test]
    fn normal_launch_and_unrelated_flags_do_not_prompt() {
        let config = Config::default();
        for flag in [
            "--accessibility-reset=done",
            "--screen-capture-reset=unknown",
            "",
        ] {
            assert_eq!(upgrade([flag].into_iter(), &config), None);
        }
    }

    #[test]
    fn restore_only_previous_trust_and_accept_legacy_installer() {
        let mut config = Config::default();
        let screen = "--screen-capture-reset=done";
        assert!(upgrade([screen].into_iter(), &config).unwrap().restore_ax);
        assert!(
            !upgrade(
                [screen, "--accessibility-reset=skipped"].into_iter(),
                &config
            )
            .unwrap()
            .restore_ax
        );
        config.ime.position = IndicatorPosition::Pointer;
        assert!(!upgrade([screen].into_iter(), &config).unwrap().restore_ax);
        assert_eq!(
            upgrade(
                [
                    "--accessibility-reset=failed",
                    "--screen-capture-reset=failed"
                ]
                .into_iter(),
                &config
            ),
            Some(Upgrade {
                screen_reset: false,
                restore_ax: true
            })
        );
        config.quick_clip.enabled = true;
        assert!(upgrade([screen].into_iter(), &config).unwrap().restore_ax);
        config.quick_clip.auto_paste = false;
        assert!(!upgrade([screen].into_iter(), &config).unwrap().restore_ax);
    }

    #[test]
    fn restart_resumes_only_once_for_same_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pending");
        fs::write(&path, VERSION).unwrap();
        assert!(take_pending(&path));
        assert!(!take_pending(&path));
        fs::write(&path, "0.0.1").unwrap();
        assert!(!take_pending(&path));
        assert!(!path.exists());
    }
}
