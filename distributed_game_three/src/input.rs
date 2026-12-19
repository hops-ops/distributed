//! Pointer orbit / wheel zoom, independent of the DOM. The wasm32 backend
//! feeds canvas events into [`OrbitInput`].

use crate::camera::{CameraRig, ViewMode};

/// Drag state for third-person orbit. First person ignores canvas drags
/// (the page uses pointer lock).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OrbitInput {
    dragging: Option<(i32, i32, i32)>,
}

impl OrbitInput {
    /// Idle.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Left-button down. Ignored in first person.
    pub fn pointer_down(&mut self, camera: &CameraRig, pointer_id: i32, x: i32, y: i32) {
        if camera.view() == ViewMode::First {
            return;
        }
        self.dragging = Some((pointer_id, x, y));
    }

    /// Pointer move. Returns the pixel delta when this pointer is dragging.
    pub fn pointer_move(&mut self, pointer_id: i32, x: i32, y: i32) -> Option<(f64, f64)> {
        let (id, last_x, last_y) = self.dragging?;
        if pointer_id != id {
            return None;
        }
        let dx = (x - last_x) as f64;
        let dy = (y - last_y) as f64;
        self.dragging = Some((id, x, y));
        Some((dx, dy))
    }

    /// Pointer up / cancel.
    pub fn pointer_up(&mut self, pointer_id: i32) {
        if self.dragging.is_some_and(|(id, _, _)| id == pointer_id) {
            self.dragging = None;
        }
    }

    /// True while a drag is active.
    #[must_use]
    pub fn dragging(&self) -> bool {
        self.dragging.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_move_reports_delta_while_dragging() {
        let camera = CameraRig::default();
        let mut input = OrbitInput::new();
        input.pointer_down(&camera, 1, 10, 20);
        assert_eq!(input.pointer_move(1, 14, 18), Some((4.0, -2.0)));
        input.pointer_up(1);
        assert_eq!(input.pointer_move(1, 20, 20), None);
    }

    #[test]
    fn first_person_ignores_canvas_orbit_drags() {
        let mut camera = CameraRig::default();
        camera.set_view(ViewMode::First);
        let mut input = OrbitInput::new();
        input.pointer_down(&camera, 1, 0, 0);
        assert!(!input.dragging());
    }

    #[test]
    fn pointer_move_ignores_a_different_pointer_id() {
        let camera = CameraRig::default();
        let mut input = OrbitInput::new();
        input.pointer_down(&camera, 1, 0, 0);
        assert_eq!(input.pointer_move(2, 5, 5), None);
        assert!(input.dragging());
    }
}
