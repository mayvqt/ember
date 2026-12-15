//! The last few minutes of temperatures, since the window opened.

use std::collections::VecDeque;

/// One reading a second.
pub const LENGTH: usize = 180;

#[derive(Default)]
pub struct History {
    pub cpu: VecDeque<Option<f32>>,
    pub gpu: VecDeque<Option<f32>>,
}

impl History {
    pub fn push(&mut self, cpu: Option<f32>, gpu: Option<f32>) {
        for (line, value) in [(&mut self.cpu, cpu), (&mut self.gpu, gpu)] {
            if line.len() == LENGTH {
                line.pop_front();
            }
            line.push_back(value);
        }
    }
}
