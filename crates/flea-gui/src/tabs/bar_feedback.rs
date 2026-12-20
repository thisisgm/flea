use super::{Frame, Labels, StripElement};
use std::{cell::RefCell, rc::Rc};

impl StripElement {
    pub fn new(frame: Frame, labels: Rc<RefCell<Labels>>) -> Self {
        Self {
            frame,
            labels,
            feedback: None,
            controls: None,
        }
    }

    pub(crate) fn with_controls(
        mut self,
        controls: Option<crate::tabs::accessibility::Controls>,
    ) -> Self {
        self.controls = controls;
        self
    }

    pub(crate) fn with_feedback(
        mut self,
        frames: Rc<RefCell<crate::tabs::held::StripFrames>>,
    ) -> Self {
        self.feedback = Some(frames);
        self
    }
}
