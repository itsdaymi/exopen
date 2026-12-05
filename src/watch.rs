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

const POLL_INTERVAL: Duration = Duration::from_millis(8);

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
    /// Sample the cursor once. Returns true if anything the UI cares about changed.
    fn tick(&self) -> bool {
        let Some((x, y)) = platform::cursor_pos() else { return false };
        let down = platform::left_button_down();
        let mut changed = false;

        if self.track_ui.load(Ordering::Relaxed) {
            let inside = self
                .rects
                .lock()
                .map(|rects| rects.iter().any(|r| x >= r[0] && x < r[2] && y >= r[1] && y < r[3]))
                .unwrap_or(false);
            let was_over = self.over_ui.load(Ordering::Relaxed);
            // Stay "over" while a drag that began on the UI is still in progress,
            // so sliders keep working when the cursor strays outside the panel.
            let over = inside || (was_over && down);
            if over != was_over {
                self.over_ui.store(over, Ordering::Relaxed);
                changed = true;
            }
        }

        let moved_x = self.x.swap(x, Ordering::Relaxed) != x;
        let moved_y = self.y.swap(y, Ordering::Relaxed) != y;
        let clicked = self.down.swap(down, Ordering::Relaxed) != down;
        let moved = moved_x || moved_y || clicked;
        if moved && self.track_motion.load(Ordering::Relaxed) {
            changed = true;
        }
        changed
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
                    if worker.tick() {
                        wake();
                    }
                    thread::sleep(POLL_INTERVAL);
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
