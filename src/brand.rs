//! The app's logo, at the sizes Windows and the UI ask for.
//!
//! The small sizes are separate, simplified drawings rather than scaled-down
//! copies, so always pick by the size that will be shown.

/// `(size in pixels, PNG file)`, smallest first.
const DRAWINGS: [(u32, &[u8]); 7] = [
    (16, include_bytes!("../assets/brand/png/exopen-16.png")),
    (24, include_bytes!("../assets/brand/png/exopen-24.png")),
    (32, include_bytes!("../assets/brand/png/exopen-32.png")),
    (48, include_bytes!("../assets/brand/png/exopen-48.png")),
    (64, include_bytes!("../assets/brand/png/exopen-64.png")),
    (128, include_bytes!("../assets/brand/png/exopen-128.png")),
    (256, include_bytes!("../assets/brand/png/exopen-256.png")),
];

/// A square RGBA image.
pub struct Logo {
    pub rgba: Vec<u8>,
    pub size: u32,
}

/// The drawing made for `size` pixels: the smallest one that is at least that
/// big, so it never has to be scaled up.
pub fn logo(size: u32) -> Logo {
    let (px, png) = DRAWINGS.iter().find(|(px, _)| *px >= size).unwrap_or(&DRAWINGS[DRAWINGS.len() - 1]);
    let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .expect("the bundled logo files are valid PNGs")
        .into_rgba8();
    debug_assert_eq!((image.width(), image.height()), (*px, *px));
    Logo { size: image.width(), rgba: image.into_raw() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_drawing_decodes_at_its_stated_size() {
        for (px, _) in DRAWINGS {
            let logo = logo(px);
            assert_eq!(logo.size, px);
            assert_eq!(logo.rgba.len(), (px * px * 4) as usize);
            // A dark tile with rounded-off, transparent corners.
            assert_eq!(logo.rgba[3], 0, "{px}px corner");
            let mid = ((px / 2 * px + px / 8) * 4) as usize;
            assert_eq!(logo.rgba[mid + 3], 255, "{px}px tile");
        }
    }

    #[test]
    fn picks_the_drawing_made_for_the_size() {
        assert_eq!(logo(1).size, 16);
        assert_eq!(logo(16).size, 16);
        assert_eq!(logo(20).size, 24);
        assert_eq!(logo(33).size, 48);
        assert_eq!(logo(4000).size, 256);
    }
}
