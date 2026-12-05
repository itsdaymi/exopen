//! Delivering a captured image: to the clipboard, to a PNG file, or both.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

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
fn file_name() -> String {
    let (y, mo, d, h, mi, s) = crate::platform::local_time();
    format!("ExoPen {y:04}-{mo:02}-{d:02} {h:02}.{mi:02}.{s:02}.png")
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

/// Sum up what happened to a screenshot. Each destination is reported on its
/// own, so a busy clipboard does not hide that the file was saved (or the
/// other way round). `Err` means at least one destination failed.
fn report(copied: Option<Result<(), String>>, saved: Option<Result<PathBuf, String>>) -> Result<String, String> {
    let mut done = Vec::new();
    let mut failed = Vec::new();
    match copied {
        Some(Ok(())) => done.push("copied to clipboard".to_owned()),
        Some(Err(e)) => failed.push(format!("could not copy to the clipboard ({e})")),
        None => {}
    }
    match saved {
        Some(Ok(folder)) => done.push(format!("saved to {}", folder.display())),
        Some(Err(e)) => failed.push(format!("could not save ({e})")),
        None => {}
    }
    match (done.is_empty(), failed.is_empty()) {
        (_, true) => Ok(format!("Screenshot {}", done.join(" · "))),
        (true, false) => Err(format!("Screenshot failed: {}", failed.join(" · "))),
        (false, false) => Err(format!("Screenshot {}, but {}", done.join(" · "), failed.join(" · "))),
    }
}

impl Job {
    /// Deliver the image. Returns a short message for the user either way.
    pub fn run(self) -> Result<String, String> {
        let copied = self.to_clipboard.then(|| {
            let image = arboard::ImageData {
                width: self.width as usize,
                height: self.height as usize,
                bytes: Cow::Borrowed(&self.pixels),
            };
            arboard::Clipboard::new().and_then(|mut c| c.set_image(image)).map_err(|e| e.to_string())
        });
        let saved = self.folder.as_ref().map(|folder| {
            let path = unique_path(folder, &file_name());
            save_png(&path, &self.pixels, self.width, self.height).map(|()| folder.clone())
        });
        report(copied, saved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_destination_is_reported_on_its_own() {
        let folder = PathBuf::from("shots");
        assert_eq!(report(Some(Ok(())), None).unwrap(), "Screenshot copied to clipboard");
        assert_eq!(
            report(Some(Ok(())), Some(Ok(folder.clone()))).unwrap(),
            "Screenshot copied to clipboard · saved to shots"
        );
        // A clipboard that is busy must not hide that the file was written.
        let partial = report(Some(Err("busy".into())), Some(Ok(folder))).unwrap_err();
        assert!(partial.starts_with("Screenshot saved to shots, but could not copy"), "{partial}");
        let none = report(Some(Err("busy".into())), Some(Err("disk full".into()))).unwrap_err();
        assert!(none.starts_with("Screenshot failed: ") && none.contains("busy") && none.contains("disk full"));
    }

    #[test]
    fn file_names_carry_the_local_time() {
        let name = file_name();
        assert!(name.starts_with("ExoPen 20") && name.ends_with(".png"), "{name}");
        assert_eq!(name.len(), "ExoPen 2026-01-31 14.05.09.png".len());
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
