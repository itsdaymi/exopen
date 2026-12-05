//! Background cursor watcher.
//!
//! While the overlay is click-through it receives no mouse events, so a small
//! thread polls the global cursor instead. It tells the UI when the cursor
//! enters or leaves the toolbar (so the window can become clickable just for
//! that moment) and feeds the cursor highlight.

use crate::platform;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// A rectangle in physical virtual-desktop pixels: `[x0, y0, x1, y1]`.
pub type ScreenRect = [i32; 4];

/// How often the cursor is sampled while it matters: it is near the toolbar
/// or the cursor highlight is following it.
const FAST_POLL: Duration = Duration::from_millis(8);
/// ...and while the cursor is somewhere else on the desktop.
const SLOW_POLL: Duration = Duration::from_millis(40);
/// Distance (physical pixels) from a UI region at which fast sampling starts.
/// A cursor flicked across it faster than that is noticed one slow interval
/// late at worst, long before anyone can click.
const NEAR: i32 = 240;

/// What one sample of the cursor found.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Sample {
    /// Something the UI cares about changed.
    changed: bool,
    /// The next sample should come soon.
    urgent: bool,
}

fn distance_to(r: &ScreenRect, x: i32, y: i32) -> i32 {
    let dx = (r[0] - x).max(x - (r[2] - 1)).max(0);
    let dy = (r[1] - y).max(y - (r[3] - 1)).max(0);
    dx.max(dy)
}

#[derive(Default)]
struct Shared {
    /// Regions that should stay clickable while the overlay is click-through.
    rects: Mutex<Vec<ScreenRect>>,
    /// Poll for cursor-over-UI transitions.
    track_ui: AtomicBool,
    /// Poll for every cursor movement.
    track_motion: AtomicBool,
    over_ui: AtomicBool,
    x: AtomicI32,
    y: AtomicI32,
    down: AtomicBool,
    stop: AtomicBool,
}

impl Shared {
    /// Sample the cursor once.
    fn tick(&self) -> Sample {
        let Some((x, y)) = platform::cursor_pos() else { return Sample::default() };
        self.sample(x, y, platform::left_button_down())
    }

    fn sample(&self, x: i32, y: i32, down: bool) -> Sample {
        let mut changed = false;
        let track_motion = self.track_motion.load(Ordering::Relaxed);
        let mut urgent = track_motion;

        if self.track_ui.load(Ordering::Relaxed) {
            let nearest = self
                .rects
                .lock()
                .ok()
                .and_then(|rects| rects.iter().map(|r| distance_to(r, x, y)).min())
                .unwrap_or(i32::MAX);
            let inside = nearest == 0;
            urgent |= nearest <= NEAR;
            let was_over = self.over_ui.load(Ordering::Relaxed);
            // Stay "over" while a drag that began on the UI is still in progress,
            // so sliders keep working when the cursor strays outside the panel.
            let over = inside || (was_over && down);
            urgent |= over;
            if over != was_over {
                self.over_ui.store(over, Ordering::Relaxed);
                changed = true;
            }
        }

        let moved_x = self.x.swap(x, Ordering::Relaxed) != x;
        let moved_y = self.y.swap(y, Ordering::Relaxed) != y;
        let clicked = self.down.swap(down, Ordering::Relaxed) != down;
        let moved = moved_x || moved_y || clicked;
        if moved && track_motion {
            changed = true;
        }
        Sample { changed, urgent }
    }
}

pub struct Watch {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Watch {
    /// Start the watcher. `wake` is called (from the watcher thread) whenever
    /// the UI should repaint.
    pub fn spawn(wake: impl Fn() + Send + 'static) -> Self {
        let shared = Arc::new(Shared::default());
        let worker = shared.clone();
        let thread = thread::Builder::new()
            .name("cursor-watch".into())
            .spawn(move || {
                while !worker.stop.load(Ordering::Relaxed) {
                    let active = worker.track_ui.load(Ordering::Relaxed) || worker.track_motion.load(Ordering::Relaxed);
                    if !active {
                        // Nothing to watch: sleep until `configure` wakes us.
                        thread::park_timeout(Duration::from_millis(500));
                        continue;
                    }
                    let sample = worker.tick();
                    if sample.changed {
                        wake();
                    }
                    thread::sleep(if sample.urgent { FAST_POLL } else { SLOW_POLL });
                }
            })
            .ok();
        Self { shared, thread }
    }

    /// Update what the watcher looks for. Samples the cursor immediately so the
    /// caller sees fresh state in the same frame.
    pub fn configure(&self, track_ui: bool, track_motion: bool, rects: Vec<ScreenRect>) {
        if let Ok(mut guard) = self.shared.rects.lock() {
            *guard = rects;
        }
        let was_idle =
            !self.shared.track_ui.load(Ordering::Relaxed) && !self.shared.track_motion.load(Ordering::Relaxed);
        self.shared.track_ui.store(track_ui, Ordering::Relaxed);
        self.shared.track_motion.store(track_motion, Ordering::Relaxed);
        if !track_ui {
            self.shared.over_ui.store(false, Ordering::Relaxed);
        }
        if track_ui || track_motion {
            self.shared.tick();
            if was_idle && let Some(t) = &self.thread {
                t.thread().unpark();
            }
        }
    }

    /// Is the cursor over one of the registered UI regions?
    pub fn over_ui(&self) -> bool {
        self.shared.over_ui.load(Ordering::Relaxed)
    }

    /// Last sampled cursor position (physical pixels) and primary button state.
    pub fn cursor(&self) -> (i32, i32, bool) {
        (
            self.shared.x.load(Ordering::Relaxed),
            self.shared.y.load(Ordering::Relaxed),
            self.shared.down.load(Ordering::Relaxed),
        )
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watching(rects: Vec<ScreenRect>, track_motion: bool) -> Shared {
        let shared = Shared::default();
        *shared.rects.lock().unwrap() = rects;
        shared.track_ui.store(true, Ordering::Relaxed);
        shared.track_motion.store(track_motion, Ordering::Relaxed);
        shared
    }

    #[test]
    fn distance_is_zero_inside_and_grows_outside() {
        let r = [100, 100, 200, 300];
        assert_eq!(distance_to(&r, 100, 100), 0);
        assert_eq!(distance_to(&r, 199, 299), 0);
        assert_eq!(distance_to(&r, 200, 150), 1);
        assert_eq!(distance_to(&r, 50, 150), 50);
        assert_eq!(distance_to(&r, 150, 500), 201);
    }

    #[test]
    fn sampling_is_relaxed_far_from_the_ui() {
        let shared = watching(vec![[0, 0, 60, 600]], false);
        // Far away: nothing changed and there is no hurry.
        assert_eq!(shared.sample(2000, 300, false), Sample { changed: false, urgent: false });
        // Getting close: sample quickly, although nothing changed yet.
        assert_eq!(shared.sample(200, 300, false), Sample { changed: false, urgent: true });
        // Entering the toolbar wakes the UI.
        assert_eq!(shared.sample(30, 300, false), Sample { changed: true, urgent: true });
        assert!(shared.over_ui.load(Ordering::Relaxed));
        // A drag that began on the toolbar keeps it "over" outside of it.
        assert_eq!(shared.sample(900, 300, true), Sample { changed: false, urgent: true });
        assert_eq!(shared.sample(900, 300, false), Sample { changed: true, urgent: false });
    }

    #[test]
    fn the_cursor_highlight_follows_every_move() {
        let shared = watching(Vec::new(), true);
        assert_eq!(shared.sample(2000, 300, false), Sample { changed: true, urgent: true });
        assert_eq!(shared.sample(2000, 300, false), Sample { changed: false, urgent: true });
        assert_eq!(shared.sample(2001, 300, false), Sample { changed: true, urgent: true });
    }
}
