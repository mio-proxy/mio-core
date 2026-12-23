//! macOS status-bar icon template helper.
//!
//! NSH 0.10.1 keeps `Tray.set()` menu handling in TypeScript while only marking
//! SVG assets as `NSImage.isTemplate = true`. This small helper locates NSH's
//! `NSStatusBarButton` on the AppKit main thread and marks its PNG image as a
//! template image directly, avoiding the `resvg` / `svg` feature dependency on
//! macOS release builds.

#[cfg(target_os = "macos")]
fn mark_button_in_view(view: &objc2_app_kit::NSView, depth: u8) -> bool {
    use objc2::Message;
    use objc2::rc::Retained;
    use objc2_app_kit::NSStatusBarButton;

    if depth > 4 {
        return false;
    }
    if let Ok(button) = Retained::downcast::<NSStatusBarButton>(view.retain()) {
        if let Some(image) = button.image() {
            image.setTemplate(true);
            button.setImage(Some(&image));
            view.setNeedsDisplay(true);
            return true;
        }
        return false;
    }
    let subviews = view.subviews();
    let count = subviews.count();
    for i in 0..count {
        let sub = subviews.objectAtIndex(i);
        if mark_button_in_view(&sub, depth + 1) {
            return true;
        }
    }
    false
}

#[cfg(target_os = "macos")]
fn mark_on_main_thread(mtm: objc2::MainThreadMarker) -> bool {
    use objc2_app_kit::NSApplication;

    let app = NSApplication::sharedApplication(mtm);
    let windows = app.windows();
    let count = windows.count();
    for i in 0..count {
        let win = windows.objectAtIndex(i);
        if let Some(content) = win.contentView()
            && mark_button_in_view(&content, 0)
        {
            return true;
        }
    }
    false
}

/// Marks the app's macOS `NSStatusBarButton` image as a native template image.
/// Returns `true` once a status-bar button image has been found and marked.
pub fn mark_macos_tray_icon_template() -> bool {
    #[cfg(target_os = "macos")]
    {
        if let Some(mtm) = objc2::MainThreadMarker::new() {
            return mark_on_main_thread(mtm);
        }
        let mut marked = false;
        dispatch2::DispatchQueue::main().exec_sync(|| {
            marked = objc2::MainThreadMarker::new()
                .map(mark_on_main_thread)
                .unwrap_or(false);
        });
        return marked;
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Toggle macOS Dock icon / running dot visibility when hiding to or reopening
/// from the menu bar status item. No-op off macOS or under `Prohibited` policy.
pub fn set_macos_dock_visible(visible: bool) -> bool {
    #[cfg(target_os = "macos")]
    {
        fn apply(mtm: objc2::MainThreadMarker, visible: bool) -> bool {
            use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

            let app = NSApplication::sharedApplication(mtm);
            let current = app.activationPolicy();
            if current == NSApplicationActivationPolicy::Prohibited {
                return false;
            }
            let target = if visible {
                NSApplicationActivationPolicy::Regular
            } else {
                NSApplicationActivationPolicy::Accessory
            };
            let ok = if current != target {
                app.setActivationPolicy(target)
            } else {
                true
            };
            if visible {
                #[allow(deprecated)]
                app.activateIgnoringOtherApps(true);
            }
            ok
        }

        if let Some(mtm) = objc2::MainThreadMarker::new() {
            return apply(mtm, visible);
        }
        dispatch2::DispatchQueue::main().exec_async(move || {
            if let Some(mtm) = objc2::MainThreadMarker::new() {
                let _ = apply(mtm, visible);
            }
        });
        return true;
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = visible;
        false
    }
}

#[cfg(test)]
mod tests {
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn mark_macos_tray_icon_template_returns_false_off_macos() {
        assert!(!super::mark_macos_tray_icon_template());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn set_macos_dock_visible_returns_false_off_macos() {
        assert!(!super::set_macos_dock_visible(false));
        assert!(!super::set_macos_dock_visible(true));
    }
}
