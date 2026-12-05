//! Actions, their key bindings and system-wide hotkey registration.

use eframe::egui::{self, Key};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::sync::mpsc::{Receiver, channel};

/// Everything that can be triggered from the toolbar, a hotkey or the tray.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Action {
    Cursor,
    Select,
    Pen,
    Highlighter,
    Eraser,
    Laser,
    Rectangle,
    Diamond,
    Ellipse,
    Arrow,
    Line,
    Text,
    Undo,
    Redo,
    Clear,
    Screenshot,
    Whiteboard,
    Blackboard,
    FadingInk,
    CursorHighlight,
    GhostMode,
    NextDisplay,
    Settings,
    Quit,
}

impl Action {
    pub const ALL: [Action; 24] = [
        Action::Cursor,
        Action::Select,
        Action::Pen,
        Action::Highlighter,
        Action::Eraser,
        Action::Laser,
        Action::Rectangle,
        Action::Diamond,
        Action::Ellipse,
        Action::Arrow,
        Action::Line,
        Action::Text,
        Action::Undo,
        Action::Redo,
        Action::Clear,
        Action::Screenshot,
        Action::Whiteboard,
        Action::Blackboard,
        Action::FadingInk,
        Action::CursorHighlight,
        Action::GhostMode,
        Action::NextDisplay,
        Action::Settings,
        Action::Quit,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Action::Cursor => "Cursor (click through)",
            Action::Select => "Select",
            Action::Pen => "Pen",
            Action::Highlighter => "Highlighter",
            Action::Eraser => "Eraser",
            Action::Laser => "Laser pointer",
            Action::Rectangle => "Rectangle",
            Action::Diamond => "Diamond",
            Action::Ellipse => "Ellipse",
            Action::Arrow => "Arrow",
            Action::Line => "Line",
            Action::Text => "Text",
            Action::Undo => "Undo",
            Action::Redo => "Redo",
            Action::Clear => "Clear screen",
            Action::Screenshot => "Screenshot",
            Action::Whiteboard => "Whiteboard",
            Action::Blackboard => "Blackboard",
            Action::FadingInk => "Fading ink",
            Action::CursorHighlight => "Cursor highlight",
            Action::GhostMode => "Ghost mode (hide toolbar)",
            Action::NextDisplay => "Move to next display",
            Action::Settings => "Settings",
            Action::Quit => "Quit ExoPen",
        }
    }

    /// The letter each action answers to. Global hotkeys default to
    /// Alt+Shift+letter; the same letter alone works while drawing.
    fn default_key(self) -> Option<Key> {
        Some(match self {
            Action::Cursor => Key::C,
            Action::Select => Key::V,
            Action::Pen => Key::P,
            Action::Highlighter => Key::H,
            Action::Eraser => Key::E,
            Action::Laser => Key::K,
            Action::Rectangle => Key::R,
            Action::Diamond => Key::D,
            Action::Ellipse => Key::O,
            Action::Arrow => Key::A,
            Action::Line => Key::L,
            Action::Text => Key::T,
            Action::Undo => Key::Z,
            Action::Redo => Key::Y,
            Action::Clear => Key::X,
            Action::Screenshot => Key::S,
            Action::Whiteboard => Key::W,
            Action::Blackboard => Key::B,
            Action::FadingInk => Key::F,
            Action::CursorHighlight => Key::M,
            Action::GhostMode => Key::G,
            Action::NextDisplay => Key::N,
            Action::Quit => Key::Q,
            Action::Settings => return None,
        })
    }

    pub fn default_hotkey(self) -> Option<Hotkey> {
        self.default_key().map(|key| Hotkey { ctrl: false, alt: true, shift: true, win: false, key })
    }
}

/// A key combination. Serialised as text such as `"Alt+Shift+P"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub key: Key,
}

impl Hotkey {
    /// Build a binding from a key press, if the key can be a global hotkey.
    /// A bare key without modifiers is rejected: it would swallow typing everywhere.
    /// `win` says whether a Windows key is held; egui does not report that one.
    pub fn from_press(key: Key, mods: egui::Modifiers, win: bool) -> Option<Self> {
        key_code(key)?;
        let hk = Hotkey { ctrl: mods.ctrl, alt: mods.alt, shift: mods.shift, win, key };
        let function_key = matches!(key_code(key), Some(c) if c >= Code::F1 && c <= Code::F24);
        (hk.ctrl || hk.alt || hk.win || function_key).then_some(hk)
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut hk = Hotkey { ctrl: false, alt: false, shift: false, win: false, key: Key::A };
        let mut key = None;
        for part in text.split('+').map(str::trim) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => hk.ctrl = true,
                "alt" => hk.alt = true,
                "shift" => hk.shift = true,
                "win" | "super" | "meta" => hk.win = true,
                _ => {
                    if key.is_some() {
                        return None;
                    }
                    key = Some(Key::from_name(part)?);
                }
            }
        }
        hk.key = key?;
        key_code(hk.key)?;
        Some(hk)
    }

    fn to_global(self) -> Option<HotKey> {
        let mut mods = Modifiers::empty();
        mods.set(Modifiers::CONTROL, self.ctrl);
        mods.set(Modifiers::ALT, self.alt);
        mods.set(Modifiers::SHIFT, self.shift);
        mods.set(Modifiers::META, self.win);
        Some(HotKey::new(Some(mods), key_code(self.key)?))
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, name) in [(self.ctrl, "Ctrl"), (self.alt, "Alt"), (self.shift, "Shift"), (self.win, "Win")] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        f.write_str(self.key.name())
    }
}

impl Serialize for Hotkey {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Hotkey {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Hotkey::parse(&text).ok_or_else(|| serde::de::Error::custom(format!("invalid hotkey: {text}")))
    }
}

/// Keys that can be bound, and their OS-level codes.
fn key_code(key: Key) -> Option<Code> {
    Some(match key {
        Key::A => Code::KeyA,
        Key::B => Code::KeyB,
        Key::C => Code::KeyC,
        Key::D => Code::KeyD,
        Key::E => Code::KeyE,
        Key::F => Code::KeyF,
        Key::G => Code::KeyG,
        Key::H => Code::KeyH,
        Key::I => Code::KeyI,
        Key::J => Code::KeyJ,
        Key::K => Code::KeyK,
        Key::L => Code::KeyL,
        Key::M => Code::KeyM,
        Key::N => Code::KeyN,
        Key::O => Code::KeyO,
        Key::P => Code::KeyP,
        Key::Q => Code::KeyQ,
        Key::R => Code::KeyR,
        Key::S => Code::KeyS,
        Key::T => Code::KeyT,
        Key::U => Code::KeyU,
        Key::V => Code::KeyV,
        Key::W => Code::KeyW,
        Key::X => Code::KeyX,
        Key::Y => Code::KeyY,
        Key::Z => Code::KeyZ,
        Key::Num0 => Code::Digit0,
        Key::Num1 => Code::Digit1,
        Key::Num2 => Code::Digit2,
        Key::Num3 => Code::Digit3,
        Key::Num4 => Code::Digit4,
        Key::Num5 => Code::Digit5,
        Key::Num6 => Code::Digit6,
        Key::Num7 => Code::Digit7,
        Key::Num8 => Code::Digit8,
        Key::Num9 => Code::Digit9,
        Key::F1 => Code::F1,
        Key::F2 => Code::F2,
        Key::F3 => Code::F3,
        Key::F4 => Code::F4,
        Key::F5 => Code::F5,
        Key::F6 => Code::F6,
        Key::F7 => Code::F7,
        Key::F8 => Code::F8,
        Key::F9 => Code::F9,
        Key::F10 => Code::F10,
        Key::F11 => Code::F11,
        Key::F12 => Code::F12,
        Key::Space => Code::Space,
        Key::Tab => Code::Tab,
        Key::Insert => Code::Insert,
        Key::Delete => Code::Delete,
        Key::Home => Code::Home,
        Key::End => Code::End,
        Key::PageUp => Code::PageUp,
        Key::PageDown => Code::PageDown,
        Key::ArrowUp => Code::ArrowUp,
        Key::ArrowDown => Code::ArrowDown,
        Key::ArrowLeft => Code::ArrowLeft,
        Key::ArrowRight => Code::ArrowRight,
        Key::Minus => Code::Minus,
        Key::Equals => Code::Equal,
        Key::Comma => Code::Comma,
        Key::Period => Code::Period,
        _ => return None,
    })
}

/// The user's bindings. `None` means the action has no hotkey.
pub type Bindings = BTreeMap<Action, Option<Hotkey>>;

pub fn default_bindings() -> Bindings {
    Action::ALL.iter().map(|&a| (a, a.default_hotkey())).collect()
}

/// Fill in actions missing from a loaded map (for example after an update
/// added new ones) and drop duplicate bindings, keeping the first.
pub fn normalise(bindings: &mut Bindings) {
    for action in Action::ALL {
        bindings.entry(action).or_insert_with(|| action.default_hotkey());
    }
    let mut seen = BTreeSet::new();
    for action in Action::ALL {
        if let Some(Some(hk)) = bindings.get(&action).copied()
            && !seen.insert(hk.to_string())
        {
            bindings.insert(action, None);
        }
    }
}

/// What a key press means while a hotkey is being recorded in Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recorded {
    /// Stop recording and keep the old binding.
    Keep,
    /// Leave the action without a hotkey.
    Clear,
    Bind(Hotkey),
    /// Not usable as a hotkey; keep listening.
    Ignore,
}

/// Interpret a key press made while recording. `win` says whether a Windows key is held.
pub fn record(key: Key, mods: egui::Modifiers, win: bool) -> Recorded {
    if key == Key::Escape {
        Recorded::Keep
    } else if matches!(key, Key::Backspace | Key::Delete) && mods.is_none() && !win {
        Recorded::Clear
    } else {
        Hotkey::from_press(key, mods, win).map_or(Recorded::Ignore, Recorded::Bind)
    }
}

/// Interpret all key presses of one frame made while recording: the first one
/// that means something decides. A modifier and its key can arrive together,
/// and the modifier alone means nothing.
pub fn record_any(presses: impl IntoIterator<Item = (Key, egui::Modifiers)>, win: bool) -> Recorded {
    presses
        .into_iter()
        .map(|(key, mods)| record(key, mods, win))
        .find(|recorded| *recorded != Recorded::Ignore)
        .unwrap_or(Recorded::Ignore)
}

/// The action bound to a bare key press while the overlay has keyboard focus:
/// the binding's key without its modifiers. Quitting always takes the full
/// combination; a stray letter must not close the app.
pub fn local_action(bindings: &Bindings, key: Key) -> Option<Action> {
    Action::ALL
        .into_iter()
        .filter(|a| *a != Action::Quit)
        .find(|a| matches!(bindings.get(a), Some(Some(hk)) if hk.key == key))
}

/// Owns the OS registrations and turns hotkey presses into actions.
pub struct HotkeyManager {
    manager: Option<GlobalHotKeyManager>,
    registered: HashMap<u32, (Action, HotKey)>,
    /// Actions whose hotkey the OS refused, usually because another app owns it.
    pub failed: BTreeSet<Action>,
    events: Receiver<u32>,
}

impl HotkeyManager {
    /// Must be created on the thread that runs the window event loop.
    /// `wake` is called whenever a hotkey fires so the UI can react.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (tx, events) = channel();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state() == HotKeyState::Pressed {
                let _ = tx.send(event.id());
                wake();
            }
        }));
        Self { manager: GlobalHotKeyManager::new().ok(), registered: HashMap::new(), failed: BTreeSet::new(), events }
    }

    /// Replace all registrations with `bindings`.
    pub fn apply(&mut self, bindings: &Bindings) {
        self.unregister_all();
        let Some(manager) = &self.manager else { return };
        for (&action, binding) in bindings {
            let Some(hotkey) = binding.and_then(Hotkey::to_global) else { continue };
            match manager.register(hotkey) {
                Ok(()) => {
                    self.registered.insert(hotkey.id(), (action, hotkey));
                }
                Err(_) => {
                    self.failed.insert(action);
                }
            }
        }
    }

    /// Drop every registration, e.g. while the user is recording a new binding.
    pub fn unregister_all(&mut self) {
        if let Some(manager) = &self.manager {
            for (_, hotkey) in self.registered.values() {
                let _ = manager.unregister(*hotkey);
            }
        }
        self.registered.clear();
        self.failed.clear();
    }

    /// Actions triggered since the last call.
    pub fn drain(&mut self) -> Vec<Action> {
        self.events.try_iter().filter_map(|id| self.registered.get(&id).map(|(a, _)| *a)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_text_round_trips() {
        for text in ["Alt+Shift+P", "Ctrl+Alt+Shift+Win+F5", "Ctrl+0", "F9"] {
            let hk = Hotkey::parse(text).unwrap();
            assert_eq!(hk.to_string(), text);
        }
    }

    #[test]
    fn parse_is_forgiving_about_case_and_spacing() {
        let hk = Hotkey::parse(" alt + SHIFT + p ").unwrap();
        assert_eq!(hk.to_string(), "Alt+Shift+P");
    }

    #[test]
    fn parse_rejects_nonsense() {
        assert!(Hotkey::parse("").is_none());
        assert!(Hotkey::parse("Alt+Shift").is_none());
        assert!(Hotkey::parse("Alt+P+Q").is_none());
        assert!(Hotkey::parse("Alt+NotAKey").is_none());
    }

    #[test]
    fn json_uses_readable_text() {
        let hk = Action::Pen.default_hotkey().unwrap();
        assert_eq!(serde_json::to_string(&hk).unwrap(), "\"Alt+Shift+P\"");
        assert_eq!(serde_json::from_str::<Hotkey>("\"Alt+Shift+P\"").unwrap(), hk);
        assert!(serde_json::from_str::<Hotkey>("\"bogus\"").is_err());
    }

    #[test]
    fn bare_letters_cannot_become_global_hotkeys() {
        assert!(Hotkey::from_press(Key::P, egui::Modifiers::NONE, false).is_none());
        assert!(Hotkey::from_press(Key::P, egui::Modifiers::SHIFT, false).is_none());
        assert!(Hotkey::from_press(Key::P, egui::Modifiers::ALT, false).is_some());
        assert!(Hotkey::from_press(Key::F8, egui::Modifiers::NONE, false).is_some());
        assert!(Hotkey::from_press(Key::Escape, egui::Modifiers::CTRL, false).is_none());
        // The Windows key counts as a modifier, although egui never reports it.
        let win = Hotkey::from_press(Key::P, egui::Modifiers::SHIFT, true).unwrap();
        assert_eq!(win.to_string(), "Shift+Win+P");
    }

    #[test]
    fn defaults_are_unique_and_registrable() {
        let bindings = default_bindings();
        let mut seen = BTreeSet::new();
        for (action, hk) in &bindings {
            if let Some(hk) = hk {
                assert!(seen.insert(hk.to_string()), "{action:?} reuses {hk}");
                assert!(hk.to_global().is_some());
            }
        }
        assert_eq!(bindings.len(), Action::ALL.len());
    }

    #[test]
    fn normalise_fills_gaps_and_removes_duplicates() {
        let mut b = Bindings::new();
        let p = Hotkey::parse("Alt+Shift+P").unwrap();
        b.insert(Action::Pen, Some(p));
        b.insert(Action::Eraser, Some(p));
        b.insert(Action::Undo, None);
        normalise(&mut b);
        assert_eq!(b.len(), Action::ALL.len());
        assert_eq!(b[&Action::Pen], Some(p));
        assert_eq!(b[&Action::Eraser], None, "duplicate binding is dropped");
        assert_eq!(b[&Action::Undo], None, "an explicitly cleared binding stays cleared");
        assert_eq!(b[&Action::Line], Action::Line.default_hotkey());
    }

    #[test]
    fn recording_tells_clearing_from_binding() {
        let none = egui::Modifiers::NONE;
        assert_eq!(record(Key::Escape, none, false), Recorded::Keep);
        assert_eq!(record(Key::Delete, none, false), Recorded::Clear);
        assert_eq!(record(Key::Backspace, none, false), Recorded::Clear);
        // With a modifier held, Delete is a key like any other.
        assert_eq!(record(Key::Delete, none, true), Recorded::Bind(Hotkey::parse("Win+Delete").unwrap()));
        assert_eq!(
            record(Key::Delete, egui::Modifiers::CTRL, false),
            Recorded::Bind(Hotkey::parse("Ctrl+Delete").unwrap())
        );
        assert_eq!(record(Key::P, none, false), Recorded::Ignore);

        // Several presses in one frame: an unusable one does not hide the next.
        let ctrl_j = Recorded::Bind(Hotkey::parse("Ctrl+J").unwrap());
        assert_eq!(record_any([(Key::P, none), (Key::J, egui::Modifiers::CTRL)], false), ctrl_j);
        assert_eq!(record_any([(Key::P, none), (Key::Escape, none)], false), Recorded::Keep);
        assert_eq!(record_any([(Key::P, none)], false), Recorded::Ignore);
        assert_eq!(record_any([], false), Recorded::Ignore);
    }

    #[test]
    fn local_keys_follow_the_bindings() {
        let mut b = default_bindings();
        assert_eq!(local_action(&b, Key::P), Some(Action::Pen));
        b.insert(Action::Pen, Hotkey::parse("Ctrl+Alt+J"));
        assert_eq!(local_action(&b, Key::J), Some(Action::Pen));
        assert_eq!(local_action(&b, Key::P), None);
        assert_eq!(b[&Action::Quit].unwrap().key, Key::Q);
        assert_eq!(local_action(&b, Key::Q), None, "a bare key never quits");
    }
}
