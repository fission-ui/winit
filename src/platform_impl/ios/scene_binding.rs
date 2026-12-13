//! A scene may connect before or after a window is shown. A session, unlike its
//! scene object, keeps its identity across disconnection and reconnection.

use std::cell::{Cell, RefCell};

#[derive(Debug)]
pub(crate) struct SceneBinding {
    pub(super) visible: Cell<bool>,
    session: RefCell<Option<String>>,
    initial_show: Cell<bool>,
}

impl SceneBinding {
    pub(super) fn new(visible: bool) -> Self {
        Self {
            visible: Cell::new(visible),
            session: RefCell::new(None),
            initial_show: Cell::new(true),
        }
    }

    /// Creating a hidden window defers the initial key request until its first show.
    /// Repeated visibility requests (e.g. scene activation) must not change focus.
    pub(super) fn take_initial_key_request(&self) -> bool {
        self.visible.get() && self.initial_show.replace(false)
    }

    /// UIKit or a host delegate can assign a scene before winit first shows the window.
    pub(super) fn assigned_to(&self, id: String) {
        *self.session.borrow_mut() = Some(id);
    }

    /// The caller supplies application scenes for the window's screen only. Avoid
    /// selecting an arbitrary member of UIKit's unordered set in multi-scene apps.
    pub(super) fn select<T>(&self, candidates: impl IntoIterator<Item = (String, T)>) -> Option<T> {
        if !self.visible.get() {
            return None;
        }
        let mut candidates = candidates.into_iter();
        let previous = self.session.borrow().clone();
        if let Some(session) = previous {
            return candidates.find(|(id, _)| *id == session).map(|(_, scene)| scene);
        }
        let (id, scene) = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        self.assigned_to(id);
        Some(scene)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_first_or_scene_first_bind_the_same_session() {
        let early = SceneBinding::new(true);
        assert_eq!(early.select::<u32>([]), None);
        let late = SceneBinding::new(true);
        for window in [early, late] {
            assert_eq!(window.select([("app".into(), 1)]), Some(1));
            assert_eq!(window.select([("other".into(), 2)]), None);
            assert_eq!(window.select([("other".into(), 2), ("app".into(), 3)]), Some(3));
        }
    }

    #[test]
    fn hiding_defers_binding_without_losing_affinity() {
        let window = SceneBinding::new(false);
        assert_eq!(window.select([("other".into(), 1)]), None);
        window.visible.set(true);
        assert_eq!(window.select([("app".into(), 2)]), Some(2));
        window.visible.set(false);
        assert_eq!(window.select([("app".into(), 3)]), None);
        window.visible.set(true);
        assert_eq!(window.select([("other".into(), 4)]), None);
    }

    #[test]
    fn initial_key_request_survives_hidden_launch_but_not_ordinary_resumes() {
        let window = SceneBinding::new(false);
        assert!(!window.take_initial_key_request());
        window.visible.set(true);
        assert!(window.take_initial_key_request());
        assert!(!window.take_initial_key_request());
        window.visible.set(false);
        window.visible.set(true);
        assert!(!window.take_initial_key_request());
    }

    #[test]
    fn preassigned_window_keeps_its_session_after_disconnection() {
        let window = SceneBinding::new(true);
        window.assigned_to("app".into());
        assert_eq!(window.select([("other".into(), 1)]), None);
        assert_eq!(window.select([("app".into(), 2)]), Some(2));
    }

    #[test]
    fn ambiguous_application_scenes_do_not_depend_on_iteration_order() {
        let window = SceneBinding::new(true);
        assert_eq!(window.select([("a".into(), 1), ("b".into(), 2)]), None);
        assert_eq!(window.select([("b".into(), 2), ("a".into(), 1)]), None);
        assert_eq!(window.select([("b".into(), 2)]), Some(2));
    }
}
