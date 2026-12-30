use anyhow::{Context, Result, ensure};
use objc2::{
    msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject},
};
use objc2_foundation::{NSBundle, NSError};
use std::ptr::null_mut;

#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C" {}

pub fn configure_login_item(enabled: bool) -> Result<()> {
    ensure!(
        NSBundle::mainBundle()
            .bundleIdentifier()
            .is_some_and(|id| id.to_string() == "dev.deskfacet.desktop"),
        "请将 DeskFacet.app 放入「应用程序」，再设置开机自启动"
    );
    let class = AnyClass::get(c"SMAppService").context("系统登录项服务不可用")?;
    // SAFETY: Selectors and NSInteger status values are defined by SMAppService.h.
    unsafe {
        let service: Retained<AnyObject> = msg_send![class, mainAppService];
        let status: isize = msg_send![&*service, status];
        if (enabled && status == 1) || (!enabled && matches!(status, 0 | 3)) {
            return Ok(());
        }
        if enabled && status == 2 {
            anyhow::bail!("系统正在等待授权。请在「通用 → 登录项与扩展」中允许 DeskFacet");
        }
        let mut error: *mut NSError = null_mut();
        let out = &mut error as *mut *mut NSError;
        let applied: bool = if enabled {
            msg_send![&*service, registerAndReturnError: out]
        } else {
            msg_send![&*service, unregisterAndReturnError: out]
        };
        let current: isize = msg_send![&*service, status];
        if enabled && current == 2 {
            anyhow::bail!("系统正在等待授权。请在「通用 → 登录项与扩展」中允许 DeskFacet");
        }
        ensure!(
            applied,
            "{}",
            error.as_ref().map_or_else(
                || "系统未接受登录项设置".to_owned(),
                |error| error.localizedDescription().to_string(),
            )
        );
    }
    Ok(())
}

pub fn open_login_item_settings() {
    if let Some(class) = AnyClass::get(c"SMAppService") {
        // SAFETY: Public SMAppService class method, called on the UI thread.
        unsafe {
            let _: () = msg_send![class, openSystemSettingsLoginItems];
        }
    }
}

/// A restored login item can point at an earlier installer's backup.
/// Don't let that copy register hotkeys or update its own login item.
pub fn is_update_backup(executable: &std::path::Path) -> bool {
    executable.ancestors().any(|dir| {
        dir.file_name().is_some_and(|n| n == "Previous.app")
            && dir
                .parent()
                .and_then(|parent| parent.file_name()?.to_str())
                .is_some_and(|n| {
                    n.starts_with(".deskfacet-update-") || n.starts_with(".simple-snip-update-")
                })
    })
}

/// Startup stops before GPUI is initialized. Leave any unsaved work in the
/// other process intact and offer the system's login item controls.
pub fn warn_legacy_instance() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSApplication};
    use objc2_foundation::ns_string;

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let _app = NSApplication::sharedApplication(mtm);
    let alert = NSAlert::new(mtm);
    alert.setMessageText(ns_string!("请先退出旧版截图工具"));
    alert.setInformativeText(ns_string!(
        "旧版仍在运行，可能占用截图和贴图快捷键。请保存标注、退出旧版，再打开 DeskFacet。如果登录后反复出现，请检查登录项中是否有指向旧版的 Previous.app。"
    ));
    alert.addButtonWithTitle(ns_string!("检查登录项"));
    alert.addButtonWithTitle(ns_string!("关闭"));
    if alert.runModal() == NSAlertFirstButtonReturn {
        open_login_item_settings();
    }
}

#[cfg(test)]
mod tests {
    use super::is_update_backup;
    use std::path::Path;
    #[test]
    fn only_reject_known_updater_backup_locations() {
        for parent in [".deskfacet-update-abcd", ".simple-snip-update-test"] {
            let dir = Path::new("/Applications").join(parent);
            assert!(is_update_backup(
                &dir.join("Previous.app/Contents/MacOS/DeskFacet")
            ));
            assert!(!is_update_backup(
                &dir.join("DeskFacet.app/Contents/MacOS/DeskFacet")
            ));
        }
        assert!(!is_update_backup(Path::new(
            "/Applications/Previous.app/Contents/MacOS/DeskFacet"
        )));
        assert!(!is_update_backup(Path::new(
            "/Applications/DeskFacet.app/Contents/MacOS/DeskFacet"
        )));
    }
}
