//! Spinners shown while a command works.

use cmac_core::ports::ProgressSink;
use indicatif::{ProgressBar, ProgressStyle};
use std::path::Path;
use std::time::Duration;

pub struct Spinner(ProgressBar);

impl Spinner {
    pub fn new() -> Self {
        let pb = ProgressBar::new_spinner();
        pb.set_style(ProgressStyle::with_template("{spinner} {pos} folders · {msg}").unwrap());
        pb.enable_steady_tick(Duration::from_millis(100));
        Self(pb)
    }

    pub fn finish(&self) {
        self.0.finish_and_clear();
    }
}

impl ProgressSink for Spinner {
    fn on_dir_scanned(&self, dirs: u64, current: &Path) {
        self.0.set_position(dirs);
        // Avoid rebuilding the message for every directory.
        if dirs % 64 == 0 {
            self.0.set_message(current.display().to_string());
        }
    }
}

/// Spinner with a fixed message, for work that reports no progress.
pub struct Busy(ProgressBar);

impl Busy {
    pub fn new(msg: &str) -> Self {
        let pb = ProgressBar::new_spinner();
        pb.set_style(ProgressStyle::with_template("{spinner} {msg} ({elapsed})").unwrap());
        pb.set_message(msg.to_string());
        pb.enable_steady_tick(Duration::from_millis(100));
        Self(pb)
    }

    pub fn finish(&self) {
        self.0.finish_and_clear();
    }
}
