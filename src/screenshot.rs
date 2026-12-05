//! Delivering a captured image: to the clipboard, to a PNG file, or both.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Job {
    /// Tightly packed RGBA rows.
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub to_clipboard: bool,
    /// Folder to save into, if saving is enabled.
    pub folder: Option<PathBuf>,
}

pub fn save_png(path: &Path, pixels: &[u8], width: u32, height: u32) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    image::save_buffer(path, pixels, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// `ExoPen 2026-01-31 14.05.09.png`, built from the local wall clock.
fn file_name(now: SystemTime) -> String {
    let secs = now.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (y, mo, d, h, mi, s) = civil_from_unix(secs as i64 + local_offset_seconds());
    format!("ExoPen {y:04}-{mo:02}-{d:02} {h:02}.{mi:02}.{s:02}.png")
}

/// Seconds to add to UTC to get local time.
fn local_offset_seconds() -> i64 {
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    /// Return value of `GetTimeZoneInformation` while daylight saving time is in effect.
    const TIME_ZONE_ID_DAYLIGHT: u32 = 2;
    // SAFETY: `info` is a valid, writable TIME_ZONE_INFORMATION; all-zero is a valid bit pattern for it.
    unsafe {
        let mut info: TIME_ZONE_INFORMATION = std::mem::zeroed();
        let id = GetTimeZoneInformation(&mut info);
        let bias = info.Bias + if id == TIME_ZONE_ID_DAYLIGHT { info.DaylightBias } else { info.StandardBias };
        -(bias as i64) * 60
    }
}

/// Convert seconds since the Unix epoch to (year, month, day, hour, minute, second).
fn civil_from_unix(secs: i64) -> (i64, i64, i64, i64, i64, i64) {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Days-to-civil algorithm by Howard Hinnant.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day, rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Pick a path in `folder` that does not overwrite an existing file.
fn unique_path(folder: &Path, name: &str) -> PathBuf {
    let first = folder.join(name);
    if !first.exists() {
        return first;
    }
    let stem = name.trim_end_matches(".png");
    (2..).map(|n| folder.join(format!("{stem} ({n}).png"))).find(|p| !p.exists()).unwrap_or(first)
}

impl Job {
    /// Deliver the image. Returns a short message for the user.
    pub fn run(self) -> Result<String, String> {
        let mut done = Vec::new();
        if self.to_clipboard {
            let image = arboard::ImageData {
                width: self.width as usize,
                height: self.height as usize,
                bytes: Cow::Borrowed(&self.pixels),
            };
            arboard::Clipboard::new().and_then(|mut c| c.set_image(image)).map_err(|e| format!("clipboard: {e}"))?;
            done.push("copied to clipboard".to_owned());
        }
        if let Some(folder) = &self.folder {
            let path = unique_path(folder, &file_name(SystemTime::now()));
            save_png(&path, &self.pixels, self.width, self.height)?;
            done.push(format!("saved to {}", folder.display()));
        }
        Ok(format!("Screenshot {}", done.join(" · ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates_are_correct() {
        assert_eq!(civil_from_unix(0), (1970, 1, 1, 0, 0, 0));
        // 2024-02-29 23:59:59 UTC, a leap day.
        assert_eq!(civil_from_unix(1_709_251_199), (2024, 2, 29, 23, 59, 59));
        assert_eq!(civil_from_unix(1_709_251_200), (2024, 3, 1, 0, 0, 0));
        // 2026-12-05 16:30:00 UTC.
        assert_eq!(civil_from_unix(1_796_488_200), (2026, 12, 5, 16, 30, 0));
    }

    #[test]
    fn saved_png_round_trips() {
        let dir = std::env::temp_dir().join(format!("exopen-shot-{}", std::process::id()));
        let path = dir.join("nested").join("a.png");
        let pixels: Vec<u8> = (0..4 * 3 * 2).map(|i| (i * 9) as u8).collect();
        save_png(&path, &pixels, 3, 2).unwrap();
        let back = image::open(&path).unwrap().to_rgba8();
        assert_eq!((back.width(), back.height()), (3, 2));
        assert_eq!(back.into_raw(), pixels);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn existing_files_are_never_overwritten() {
        let dir = std::env::temp_dir().join(format!("exopen-unique-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(unique_path(&dir, "shot.png"), dir.join("shot.png"));
        std::fs::write(dir.join("shot.png"), b"x").unwrap();
        assert_eq!(unique_path(&dir, "shot.png"), dir.join("shot (2).png"));
        std::fs::write(dir.join("shot (2).png"), b"x").unwrap();
        assert_eq!(unique_path(&dir, "shot.png"), dir.join("shot (3).png"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn job_saves_into_folder() {
        let dir = std::env::temp_dir().join(format!("exopen-job-{}", std::process::id()));
        let job = Job { pixels: vec![255; 16], width: 2, height: 2, to_clipboard: false, folder: Some(dir.clone()) };
        let message = job.run().unwrap();
        assert!(message.contains("saved to"), "{message}");
        let files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(files.len(), 1);
        assert!(files[0].file_name().to_string_lossy().starts_with("ExoPen "));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
