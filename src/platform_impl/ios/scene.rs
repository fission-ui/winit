//! UIApplicationMain can connect the application's scene either before or after
//! winit shows its first window. Windows created with initWithFrame: may start on
//! UIKit's legacy screen-based scene, which does not display a scene-based app.

use std::cell::RefCell;
use std::ptr;

use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2::{msg_send, msg_send_id, ClassType, DeclaredClass};
use objc2_ui_kit::{UIApplication, UIWindowScene};

use super::app_state::os_capabilities;
use super::window::WinitUIWindow;

thread_local! {
    static WINDOWS: RefCell<Vec<Weak<WinitUIWindow>>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn remember(window: &Retained<WinitUIWindow>) {
    if os_capabilities().scenes {
        WINDOWS.with(|windows| {
            let mut windows = windows.borrow_mut();
            windows.retain(|weak| weak.load().is_some());
            windows.push(Weak::from_retained(window));
        });
    }
}

/// Called only on the main thread on iOS 13+. The notification can also be for
/// a non-window scene (e.g. CarPlay).
fn as_window_scene(object: &AnyObject) -> Option<&UIWindowScene> {
    // SAFETY: UIKit scenes inherit NSObject. Check the dynamic class before casting.
    let is_window: bool = unsafe { msg_send![object, isKindOfClass: UIWindowScene::class()] };
    is_window.then(|| unsafe { &*(object as *const AnyObject).cast::<UIWindowScene>() })
}

fn role(scene: &UIWindowScene) -> String {
    // SAFETY: Only reached for a UIWindowScene on iOS 13+ on the main thread.
    unsafe { scene.session().role() }.to_string()
}

fn session_id(scene: &UIWindowScene) -> String {
    // SAFETY: Only reached for a UIWindowScene on iOS 13+ on the main thread.
    unsafe { scene.session().persistentIdentifier() }.to_string()
}

fn same_screen(window: &WinitUIWindow, scene: &UIWindowScene) -> bool {
    // SAFETY: Only reached for a UIWindowScene on iOS 13+ on the main thread.
    let screen = unsafe { scene.screen() };
    ptr::eq(&*window.screen(), &*screen)
}

const APPLICATION: &str = "UIWindowSceneSessionRoleApplication";

/// Never reparent a window owned by an app or external-display scene. In
/// particular do not reset its screen during the pre-launch window workaround.
pub(super) fn assigned(window: &WinitUIWindow) -> bool {
    if !os_capabilities().scenes {
        return false;
    }
    // SAFETY: windowScene is available from iOS 13.
    unsafe { window.windowScene() }.is_some_and(|scene| {
        let role = role(&scene);
        if role == APPLICATION || role.starts_with("UIWindowSceneSessionRoleExternalDisplay") {
            window.ivars().assigned_to(session_id(&scene));
            true
        } else {
            false
        }
    })
}

/// The connecting scene need not be in connectedScenes yet. Do not retain it, or
/// its session, on the window: UIKit owns the scene's lifetime.
fn attach(
    application: &UIApplication,
    window: &WinitUIWindow,
    connecting: Option<&UIWindowScene>,
) -> bool {
    if !os_capabilities().scenes || !window.ivars().visible.get() || assigned(window) {
        return false;
    }

    if connecting.is_some_and(|scene| !same_screen(window, scene)) {
        return false;
    }
    // SAFETY: guarded by the iOS 13 capability check.
    let connected = unsafe { application.connectedScenes() };
    let candidates = connected
        .iter()
        .filter_map(|scene| as_window_scene(scene))
        .filter(|scene| !connecting.is_some_and(|other| ptr::eq(*scene, other)))
        .chain(connecting)
        .filter_map(|scene| {
            // SAFETY: These are UIWindowScenes on the main thread on iOS 13+.
            if role(scene) != APPLICATION || !same_screen(window, scene) {
                return None;
            }
            Some((session_id(scene), scene))
        });
    let Some(scene) = window.ivars().select(candidates) else { return false };
    if connecting.is_some_and(|other| !ptr::eq(scene, other)) {
        return false;
    }
    // SAFETY: This scene manages the same screen and matches the window's session.
    unsafe { window.setWindowScene(Some(scene)) };
    true
}

fn application() -> Option<Retained<UIApplication>> {
    // SAFETY: as in EventLoop::run; sharedApplication is nil before UIApplicationMain.
    unsafe { msg_send_id![UIApplication::class(), sharedApplication] }
}

fn has_key_window(application: &UIApplication, window: &WinitUIWindow) -> bool {
    if os_capabilities().scenes {
        // SAFETY: windowScene and windows are available on iOS 13. The keyWindow
        // accessor on UIWindowScene is only available starting with iOS 15.
        if let Some(scene) = unsafe { window.windowScene() } {
            return unsafe { scene.windows() }.iter().any(|w| w.isKeyWindow());
        }
    }
    #[allow(deprecated)]
    application
        .windows()
        .iter()
        .any(|w| w.isKeyWindow() && ptr::eq(&*w.screen(), &*window.screen()))
}

fn present(application: &UIApplication, window: &WinitUIWindow, request_key: bool) {
    if !window.ivars().visible.get() {
        return;
    }
    if request_key && !has_key_window(application, window) {
        window.makeKeyAndVisible();
    } else {
        window.setHidden(false);
    }
}

pub(super) fn show(window: &WinitUIWindow) {
    // A pre-launch visibility change updates intent only. did_finish_launching
    // will replay it after UIApplication exists.
    let Some(application) = application() else { return };
    if window.ivars().visible.get() {
        attach(&application, window, None);
        present(&application, window, window.ivars().take_initial_key_request());
    }
}

pub(super) fn scene_will_connect(object: &AnyObject) {
    let Some(scene) = as_window_scene(object) else { return };
    if role(scene) != APPLICATION {
        return;
    }
    let Some(application) = application() else { return };
    // UIKit can call back into winit while moving a window. Release the borrow first.
    let windows: Vec<_> =
        WINDOWS.with(|w| w.borrow().iter().filter_map(|weak| weak.load()).collect());
    for window in windows {
        if window.isHidden() {
            continue;
        }
        let was_key = window.isKeyWindow();
        if attach(&application, &window, Some(scene)) {
            present(&application, &window, was_key);
        }
    }
}
