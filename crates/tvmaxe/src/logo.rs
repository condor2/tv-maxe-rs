//! Shrinking the channel logos before they are stored. The lists point to
//! pictures of thousands of pixels, shown at 24 (at most 96) pixels.

use gtk::gdk_pixbuf::{InterpType, Pixbuf, PixbufLoader, prelude::*};
use std::path::Path;
use tvmaxe_core::{Database, Result};

/// The largest size on screen is 96 pixels; the usual 24 and 32 stay
/// sharp on HiDPI screens too.
const MAX_PIXELS: i32 = 128;

/// Smaller files are left alone when the old logos are shrunk.
const MIN_BYTES: usize = 4 * 1024;

/// Set (to [`MAX_PIXELS`]) once the logos stored by older versions were shrunk.
const DONE_KEY: &str = "logos_max_pixels";

/// A smaller PNG of the logo, or `None` if it is best kept as it is: already
/// small, a drawing (SVG) or a format that cannot be read.
pub fn shrink(data: &[u8]) -> Option<Vec<u8>> {
    if data.starts_with(b"<") {
        return None;
    }
    let picture = decode(data)?;
    let (width, height) = (picture.width(), picture.height());
    let largest = width.max(height);
    let small = if largest > MAX_PIXELS {
        let scaled = |side: i32| {
            let side = f64::from(side) * f64::from(MAX_PIXELS) / f64::from(largest);
            (side.round() as i32).max(1)
        };
        picture.scale_simple(scaled(width), scaled(height), InterpType::Bilinear)?
    } else {
        picture
    };
    let png = small.save_to_bufferv("png", &[("compression", "9")]).ok()?;
    (png.len() < data.len()).then_some(png)
}

fn decode(data: &[u8]) -> Option<Pixbuf> {
    let loader = PixbufLoader::new();
    let written = loader.write(data);
    // Must be closed even after an error.
    let closed = loader.close();
    written.and(closed).ok()?;
    loader.pixbuf()
}

/// Shrinks the logos stored by older versions, once. Slow: for a worker thread.
/// Returns how many were shrunk.
pub fn shrink_stored(db_path: &Path) -> Result<usize> {
    let mut db = Database::open(db_path)?;
    if db.setting::<i32>(DONE_KEY) == Some(MAX_PIXELS) {
        return Ok(0);
    }
    let mut shrunk = 0;
    for urls in db.logos_over(MIN_BYTES)?.chunks(50) {
        let mut smaller = Vec::new();
        for url in urls {
            if let Some(data) = db.logo(url)?
                && let Some(small) = shrink(&data)
            {
                smaller.push((url.clone(), small));
            }
        }
        shrunk += smaller.len();
        db.replace_logos(&smaller)?;
    }
    if shrunk > 0 {
        db.compact()?;
    }
    db.set_setting(DONE_KEY, MAX_PIXELS)?;
    Ok(shrunk)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::gdk_pixbuf::Colorspace;

    fn picture(width: i32, height: i32) -> Vec<u8> {
        let p = Pixbuf::new(Colorspace::Rgb, true, 8, width, height).unwrap();
        // Half transparent red.
        p.fill(0xff00_0080);
        p.save_to_bufferv("png", &[]).unwrap()
    }

    /// A picture that does not compress well, like a photo.
    fn noise(side: i32) -> Vec<u8> {
        let mut x = 1u32;
        let pixels: Vec<u8> = (0..side * side * 3)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 24) as u8
            })
            .collect();
        let bytes = gtk::glib::Bytes::from_owned(pixels);
        Pixbuf::from_bytes(&bytes, Colorspace::Rgb, false, 8, side, side, side * 3)
            .save_to_bufferv("png", &[])
            .unwrap()
    }

    #[test]
    fn large_logos_are_shrunk() {
        let small = shrink(&picture(1000, 500)).unwrap();
        let p = decode(&small).unwrap();
        assert_eq!((p.width(), p.height()), (128, 64), "the shape stays");
        assert!(p.has_alpha());
        assert_eq!(p.read_pixel_bytes()[..4], [0xff, 0, 0, 0x80]);
        assert!(shrink(&small).is_none(), "nothing more to gain");
        let thin = decode(&shrink(&picture(2000, 2)).unwrap()).unwrap();
        assert_eq!((thin.width(), thin.height()), (128, 1));
    }

    #[test]
    fn other_files_are_left_alone() {
        assert!(shrink(b"<svg xmlns='http://www.w3.org/2000/svg'/>").is_none());
        assert!(shrink(b"\x89PNG broken").is_none());
        assert!(shrink(b"").is_none());
    }

    #[test]
    fn stored_logos_are_shrunk_once() {
        let path = std::env::temp_dir().join(format!("tvmaxe-logos-{}.db", std::process::id()));
        let clean = || {
            for ext in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
            }
        };
        clean();
        let db = Database::open(&path).unwrap();
        let large = noise(1000);
        db.store_logo("large", Some(&large)).unwrap();
        db.store_logo("broken", Some(&[7; 9000])).unwrap();
        db.store_logo("failed", None).unwrap();
        assert_eq!(shrink_stored(&path).unwrap(), 1);
        assert!(db.logo("large").unwrap().unwrap().len() < large.len() / 10);
        assert_eq!(db.logo("broken").unwrap().unwrap(), [7; 9000]);
        assert!(db.logo("failed").unwrap().is_none());
        assert!(
            std::fs::metadata(&path).unwrap().len() < large.len() as u64 / 2,
            "the space is given back"
        );
        db.store_logo("large", Some(&large)).unwrap();
        assert_eq!(shrink_stored(&path).unwrap(), 0, "only once");
        drop(db);
        clean();
    }
}
