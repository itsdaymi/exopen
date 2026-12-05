//! Scripted input for automated end-to-end checks (`exopen --script FILE`).
//!
//! A script feeds synthetic pointer and keyboard events straight into the UI,
//! so the real mouse is never touched, and can save screenshots of the result.
//! One command per line; `#` starts a comment:
//!
//! ```text
//! wait 300                 # milliseconds
//! move 400 300             # logical pixels on the overlay's display
//! down | up                # primary button
//! click 400 300
//! drag 100 100 500 400 [steps]
//! key P [ctrl] [shift] [alt]
//! type some text
//! scroll -3                # mouse wheel, in lines; negative scrolls down
//! action Pen               # any `Action` name
//! hittest auto|off         # `off` (default) keeps the overlay click-through
//! shot C:\out.png          # capture the overlay's display
//! shot C:\out.png 0 0 400 300   # ...or just this area (x y width height)
//! quit
//! ```

use crate::hotkeys::Action;
use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, pos2};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Wait(u64),
    Move(Pos2),
    Down,
    Up,
    Key(Key, Modifiers),
    Type(String),
    /// Mouse wheel movement in lines.
    Scroll(f32),
    Action(Action),
    HitTest(bool),
    /// Save a capture of the display, or of `[x, y, width, height]` on it.
    Shot(PathBuf, Option<[f32; 4]>),
    Quit,
}

/// Side effects the application must carry out for a step.
pub enum Request {
    Action(Action),
    HitTest(bool),
    Shot(PathBuf, Option<[f32; 4]>),
    Quit,
}

pub struct Script {
    steps: Vec<Step>,
    next: usize,
    wait_until: Option<Instant>,
    pointer: Pos2,
}

fn parse_action(name: &str) -> Option<Action> {
    Action::ALL.into_iter().find(|a| format!("{a:?}").eq_ignore_ascii_case(name))
}

/// Parse a script. Returns the offending line on error.
pub fn parse(text: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let err = || format!("line {}: cannot parse `{}`", n + 1, raw.trim());
        let (cmd, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        let nums: Vec<f32> = rest.split_whitespace().filter_map(|t| t.parse().ok()).collect();
        match cmd.to_ascii_lowercase().as_str() {
            "wait" => steps.push(Step::Wait(rest.parse().map_err(|_| err())?)),
            "move" if nums.len() == 2 => steps.push(Step::Move(pos2(nums[0], nums[1]))),
            "down" => steps.push(Step::Down),
            "up" => steps.push(Step::Up),
            "click" if nums.len() == 2 => {
                steps.extend([Step::Move(pos2(nums[0], nums[1])), Step::Down, Step::Up]);
            }
            "drag" if nums.len() == 4 || nums.len() == 5 => {
                let (from, to) = (pos2(nums[0], nums[1]), pos2(nums[2], nums[3]));
                let count = nums.get(4).map_or(12, |n| (*n as usize).max(1));
                steps.extend([Step::Move(from), Step::Down]);
                for i in 1..=count {
                    steps.push(Step::Move(from.lerp(to, i as f32 / count as f32)));
                }
                steps.push(Step::Up);
            }
            "key" => {
                let mut parts = rest.split_whitespace();
                let key = parts.next().and_then(Key::from_name).ok_or_else(err)?;
                let mut mods = Modifiers::NONE;
                for m in parts {
                    match m.to_ascii_lowercase().as_str() {
                        "ctrl" => mods |= Modifiers::CTRL | Modifiers::COMMAND,
                        "shift" => mods |= Modifiers::SHIFT,
                        "alt" => mods |= Modifiers::ALT,
                        _ => return Err(err()),
                    }
                }
                steps.push(Step::Key(key, mods));
            }
            "type" => steps.push(Step::Type(rest.to_owned())),
            "scroll" if nums.len() == 1 => steps.push(Step::Scroll(nums[0])),
            "action" => steps.push(Step::Action(parse_action(rest).ok_or_else(err)?)),
            "hittest" => steps.push(Step::HitTest(match rest {
                "auto" => true,
                "off" => false,
                _ => return Err(err()),
            })),
            "shot" if !rest.is_empty() => {
                // An optional trailing `x y w h` selects an area; the rest is the path.
                let words: Vec<&str> = rest.split_whitespace().collect();
                let tail: Vec<f32> = words.iter().rev().take(4).rev().filter_map(|t| t.parse().ok()).collect();
                if words.len() > 4 && tail.len() == 4 {
                    let path = words[..words.len() - 4].join(" ");
                    steps.push(Step::Shot(PathBuf::from(path), Some([tail[0], tail[1], tail[2], tail[3]])));
                } else {
                    steps.push(Step::Shot(PathBuf::from(rest), None));
                }
            }
            "quit" => steps.push(Step::Quit),
            _ => return Err(err()),
        }
    }
    Ok(steps)
}

impl Script {
    pub fn new(steps: Vec<Step>) -> Self {
        Self { steps, next: 0, wait_until: None, pointer: pos2(0.0, 0.0) }
    }

    pub fn finished(&self) -> bool {
        self.next >= self.steps.len()
    }

    /// Run at most one step for this frame: inject its input events and
    /// return any side effect the app must perform.
    pub fn advance(&mut self, raw: &mut egui::RawInput) -> Option<Request> {
        // Real mouse input would fight with the script; ignore it.
        raw.events.retain(|e| {
            !matches!(
                e,
                Event::PointerMoved(_) | Event::PointerButton { .. } | Event::PointerGone | Event::MouseWheel { .. }
            )
        });
        // The overlay never takes focus during a scripted run; typed text still has to land.
        raw.focused = true;
        if self.finished() {
            return None;
        }
        if let Some(until) = self.wait_until {
            if Instant::now() < until {
                return None;
            }
            self.wait_until = None;
        }
        let step = self.steps[self.next].clone();
        self.next += 1;
        let button = |pressed| Event::PointerButton {
            pos: self.pointer,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        match step {
            Step::Wait(ms) => self.wait_until = Some(Instant::now() + Duration::from_millis(ms)),
            Step::Move(p) => {
                self.pointer = p;
                raw.events.push(Event::PointerMoved(p));
            }
            Step::Down => raw.events.push(button(true)),
            Step::Up => raw.events.push(button(false)),
            Step::Key(key, modifiers) => {
                raw.modifiers = modifiers;
                for pressed in [true, false] {
                    raw.events.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
                }
            }
            Step::Type(text) => raw.events.push(Event::Text(text)),
            Step::Scroll(lines) => raw.events.push(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0.0, lines),
                phase: egui::TouchPhase::Move,
                modifiers: Modifiers::NONE,
            }),
            Step::Action(a) => return Some(Request::Action(a)),
            Step::HitTest(on) => return Some(Request::HitTest(on)),
            Step::Shot(path, area) => return Some(Request::Shot(path, area)),
            Step::Quit => return Some(Request::Quit),
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_every_command() {
        let steps = parse(
            "# demo\nwait 250\nmove 10 20\ndown\nup\nkey Z ctrl shift\ntype hello world # trailing\naction Pen\n\
             hittest auto\nshot C:\\tmp\\a.png\nquit\n",
        )
        .unwrap();
        assert_eq!(steps[0], Step::Wait(250));
        assert_eq!(steps[1], Step::Move(pos2(10.0, 20.0)));
        assert_eq!(steps[2], Step::Down);
        assert_eq!(steps[3], Step::Up);
        assert_eq!(steps[4], Step::Key(Key::Z, Modifiers::CTRL | Modifiers::COMMAND | Modifiers::SHIFT));
        assert_eq!(steps[5], Step::Type("hello world".into()));
        assert_eq!(steps[6], Step::Action(Action::Pen));
        assert_eq!(steps[7], Step::HitTest(true));
        assert_eq!(steps[8], Step::Shot(PathBuf::from("C:\\tmp\\a.png"), None));
        assert_eq!(steps[9], Step::Quit);
    }

    #[test]
    fn drag_expands_to_press_moves_release() {
        let steps = parse("drag 0 0 100 50 4").unwrap();
        assert_eq!(steps.len(), 2 + 4 + 1);
        assert_eq!(steps[0], Step::Move(pos2(0.0, 0.0)));
        assert_eq!(steps[1], Step::Down);
        assert_eq!(steps[5], Step::Move(pos2(100.0, 50.0)));
        assert_eq!(steps[6], Step::Up);
    }

    #[test]
    fn shot_takes_an_optional_area() {
        assert_eq!(
            parse("shot C:\\my shots\\a.png 10 20 300 200").unwrap(),
            vec![Step::Shot(PathBuf::from("C:\\my shots\\a.png"), Some([10.0, 20.0, 300.0, 200.0]))]
        );
        assert_eq!(parse("shot out 1.png").unwrap(), vec![Step::Shot(PathBuf::from("out 1.png"), None)]);
        assert_eq!(parse("scroll -3").unwrap(), vec![Step::Scroll(-3.0)]);
    }

    #[test]
    fn click_is_move_down_up() {
        assert_eq!(parse("click 5 6").unwrap(), vec![Step::Move(pos2(5.0, 6.0)), Step::Down, Step::Up]);
    }

    #[test]
    fn errors_name_the_line() {
        let e = parse("wait 10\nbogus 1 2\n").unwrap_err();
        assert!(e.contains("line 2"), "{e}");
        assert!(parse("action NotAThing").is_err());
        assert!(parse("move 1").is_err());
        assert!(parse("key Nope").is_err());
    }
}
