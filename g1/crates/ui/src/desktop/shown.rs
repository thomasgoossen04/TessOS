//! `Shown`: what a window shows, so that a driver can leave out a frame that looks the same.

use crate::paint::{DrawCommand, DrawList};

/// The latest frame a window was given.
#[derive(Default)]
pub(crate) struct Shown {
    list: Option<DrawList>,
}

impl Shown {
    /// Whether drawing `list` would change nothing. While something is `animating`, custom shaders
    /// may move with nothing but the time.
    pub(crate) fn is(&self, list: &DrawList, animating: bool) -> bool {
        self.list.as_ref().is_some_and(|shown| {
            shown.size == list.size
                && shown.scale == list.scale
                && shown.background == list.background
                && shown.commands == list.commands
        }) && !(animating
            && list
                .commands
                .iter()
                .any(|c| matches!(c, DrawCommand::Shader { .. })))
    }

    pub(crate) fn set(&mut self, list: &DrawList) {
        let shown = self.list.get_or_insert_default();
        shown.size = list.size;
        shown.scale = list.scale;
        shown.background = list.background;
        shown.commands.clone_from(&list.commands);
    }

    /// The window may have lost its picture, so the next frame is drawn whatever it is.
    pub(crate) fn forget(&mut self) {
        self.list = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, Rect, Shader};

    fn list(command: DrawCommand) -> DrawList {
        DrawList {
            scale: 1.0,
            commands: vec![command],
            ..DrawList::default()
        }
    }

    #[test]
    fn only_a_frame_that_looks_the_same_is_left_out() {
        let rect = Rect::new(0.0, 0.0, 10.0, 10.0);
        let clip = DrawCommand::PushClip {
            rect,
            corner_radius: 2.0,
        };
        let first = list(clip);
        let mut shown = Shown::default();
        assert!(!shown.is(&first, false));
        shown.set(&first);
        let mut later = first.clone();
        later.time = 5.0;
        assert!(shown.is(&later, true));
        later.background = Color::WHITE;
        assert!(!shown.is(&later, false));
        assert!(!shown.is(&list(DrawCommand::PopClip), false));
        shown.forget();
        assert!(!shown.is(&first, false));
    }

    #[test]
    fn an_animated_shader_is_always_drawn() {
        let shader = list(DrawCommand::Shader {
            shader: Shader(0),
            rect: Rect::new(0.0, 0.0, 10.0, 10.0),
            clip: Rect::new(0.0, 0.0, 10.0, 10.0),
            corner_radius: 0.0,
            opacity: 1.0,
            p0: [0.0; 4],
            p1: [0.0; 4],
        });
        let mut shown = Shown::default();
        shown.set(&shader);
        assert!(shown.is(&shader, false));
        assert!(!shown.is(&shader, true));
    }
}
