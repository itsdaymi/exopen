//! User preferences, persisted as JSON in the per-user config directory.

use crate::hotkeys::{self, Bindings};
use crate::model::{Color, FontFamily, Style};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// How long fading ink stays fully visible before it dissolves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FadeTime {
    Short,
    #[default]
    Medium,
    Long,
}

impl FadeTime {
    pub fn seconds(self) -> f32 {
        match self {
            FadeTime::Short => 2.0,
            FadeTime::Medium => 5.0,
            FadeTime::Long => 10.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FadeTime::Short => "Short",
            FadeTime::Medium => "Medium",
            FadeTime::Long => "Long",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Style applied to newly drawn shapes. `style.width` is the shape stroke width.
    pub style: Style,
    pub pen_width: f32,
    pub highlighter_width: f32,
    pub eraser_size: f32,
    pub font: FontFamily,
    pub font_size: f32,
    /// Colours the user picked with the custom colour picker, most recent first.
    pub custom_colors: Vec<Color>,

    pub fading_ink: bool,
    pub fade_time: FadeTime,

    pub cursor_highlight: bool,
    pub highlight_color: Color,
    pub highlight_size: f32,

    /// Vary pen width with stylus pressure when a pen is used.
    pub pen_pressure: bool,

    pub screenshot_to_clipboard: bool,
    pub screenshot_to_file: bool,
    /// Where screenshots are saved. `None` uses `Pictures/ExoPen`.
    pub screenshot_dir: Option<PathBuf>,

    /// Toolbar position in logical pixels from the display's top-left corner.
    pub toolbar_pos: Option<[f32; 2]>,
    pub hotkeys: Bindings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            style: Style::default(),
            pen_width: 4.0,
            highlighter_width: 22.0,
            eraser_size: 18.0,
            font: FontFamily::Hand,
            font_size: 32.0,
            custom_colors: Vec::new(),
            fading_ink: false,
            fade_time: FadeTime::Medium,
            cursor_highlight: false,
            highlight_color: Color::hex(0xffd43b),
            highlight_size: 30.0,
            pen_pressure: true,
            screenshot_to_clipboard: true,
            screenshot_to_file: true,
            screenshot_dir: None,
            toolbar_pos: None,
            hotkeys: hotkeys::default_bindings(),
        }
    }
}

impl Settings {
    /// Default location: `%APPDATA%/ExoPen/settings.json`.
    pub fn default_path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("ExoPen").join("settings.json"))
    }

    /// Load settings, falling back to defaults when the file is missing or unreadable.
    pub fn load(path: &Path) -> Self {
        let mut settings = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Settings>(&text).ok())
            .unwrap_or_default();
        settings.sanitise();
        settings
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        // Write to a sibling file first so a crash cannot leave a half-written config.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)
    }

    /// Clamp values that a hand-edited file could have pushed out of range.
    pub fn sanitise(&mut self) {
        self.style.width = self.style.width.clamp(1.0, 24.0);
        self.style.opacity = self.style.opacity.clamp(0.1, 1.0);
        self.pen_width = self.pen_width.clamp(1.0, 24.0);
        self.highlighter_width = self.highlighter_width.clamp(6.0, 60.0);
        self.eraser_size = self.eraser_size.clamp(6.0, 80.0);
        self.font_size = self.font_size.clamp(10.0, 160.0);
        self.highlight_size = self.highlight_size.clamp(12.0, 80.0);
        self.custom_colors.truncate(8);
        hotkeys::normalise(&mut self.hotkeys);
    }

    pub fn screenshot_folder(&self) -> PathBuf {
        self.screenshot_dir.clone().unwrap_or_else(|| {
            dirs::picture_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from(".")).join("ExoPen")
        })
    }

    /// Remember a custom colour, keeping the list short and free of duplicates.
    pub fn remember_color(&mut self, color: Color) {
        self.custom_colors.retain(|c| *c != color);
        self.custom_colors.insert(0, color);
        self.custom_colors.truncate(8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkeys::Action;

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("exopen-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("nested").join("settings.json")
    }

    #[test]
    fn save_then_load_round_trips() {
        let path = temp_file("roundtrip");
        let mut s = Settings {
            pen_width: 9.0,
            fading_ink: true,
            fade_time: FadeTime::Long,
            toolbar_pos: Some([12.0, 34.0]),
            ..Settings::default()
        };
        s.hotkeys.insert(Action::Pen, None);
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
        let _ = std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn missing_or_corrupt_file_gives_defaults() {
        let path = temp_file("corrupt");
        assert_eq!(Settings::load(&path), Settings::default());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        let _ = std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn partial_file_keeps_defaults_for_the_rest() {
        let path = temp_file("partial");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{ "pen_width": 7.0, "hotkeys": { "Pen": "Ctrl+Alt+J" } }"#).unwrap();
        let s = Settings::load(&path);
        assert_eq!(s.pen_width, 7.0);
        assert_eq!(s.highlighter_width, Settings::default().highlighter_width);
        assert_eq!(s.hotkeys[&Action::Pen].unwrap().to_string(), "Ctrl+Alt+J");
        assert_eq!(s.hotkeys[&Action::Eraser], Action::Eraser.default_hotkey());
        let _ = std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        let mut s = Settings { pen_width: 900.0, font_size: 1.0, ..Settings::default() };
        s.style.opacity = 0.0;
        s.sanitise();
        assert_eq!(s.pen_width, 24.0);
        assert_eq!(s.font_size, 10.0);
        assert_eq!(s.style.opacity, 0.1);
    }

    #[test]
    fn custom_colours_are_deduplicated_and_capped() {
        let mut s = Settings::default();
        for i in 0..12u8 {
            s.remember_color(Color::rgb(i, 0, 0));
        }
        s.remember_color(Color::rgb(5, 0, 0));
        assert_eq!(s.custom_colors.len(), 8);
        assert_eq!(s.custom_colors[0], Color::rgb(5, 0, 0));
        assert_eq!(s.custom_colors.iter().filter(|c| **c == Color::rgb(5, 0, 0)).count(), 1);
    }
}
