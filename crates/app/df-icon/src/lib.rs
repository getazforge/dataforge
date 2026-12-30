//! The raster sizes of the app's icon, scaled from the owner's 1024 px image at build
//! time: for the app's build script and, through this crate's binary, for the packages.

use std::fs::{self, File};
use std::path::Path;

use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::imageops::{self, FilterType};
use image::{DynamicImage, ExtendedColorType, ImageResult, Rgba, RgbaImage};

const SOURCE: &[u8] = include_bytes!("../../df-app/assets/icon/dataforge.png");

/// The sizes Windows picks from; an ICO file holds none larger than 256.
const ICO_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

/// The sizes both a Linux icon theme and a macOS ICNS file have a place for.
const PNG_SIZES: [u32; 7] = [16, 32, 48, 64, 128, 256, 512];

pub fn source() -> ImageResult<RgbaImage> {
    Ok(image::load_from_memory(SOURCE)?.into_rgba8())
}

/// `source` as a square of `size` pixels.
pub fn scaled(source: &RgbaImage, size: u32) -> RgbaImage {
    imageops::resize(source, size, size, FilterType::Lanczos3)
}

pub fn write_ico(source: &RgbaImage, path: &Path) -> ImageResult<()> {
    let frames = ICO_SIZES
        .map(|size| IcoFrame::as_png(&scaled(source, size), size, size, ExtendedColorType::Rgba8))
        .into_iter()
        .collect::<ImageResult<Vec<_>>>()?;
    IcoEncoder::new(File::create(path)?).encode_images(&frames)
}

/// The pictures of the Windows installer, in the sizes WiX fixes. It writes its own text over
/// them: on the left of the banner, and right of the first 164 pixels of the dialog.
fn write_installer_images(source: &RgbaImage, directory: &Path) -> ImageResult<()> {
    let white = Rgba([255; 4]);
    let mut banner = RgbaImage::from_pixel(493, 58, white);
    imageops::overlay(&mut banner, &scaled(source, 42), 441, 8);

    let mut dialog = RgbaImage::from_pixel(493, 312, white);
    imageops::overlay(&mut dialog, &scaled(source, 128), 18, 92);

    for (image, name) in [(banner, "banner.bmp"), (dialog, "dialog.bmp")] {
        // Windows Installer reads no transparency.
        DynamicImage::from(image)
            .into_rgb8()
            .save(directory.join(name))?;
    }
    Ok(())
}

/// Writes every icon the packages of `target_os` need to `directory`.
pub fn write_package_icons(directory: &Path, target_os: &str) -> ImageResult<()> {
    fs::create_dir_all(directory)?;
    let source = source()?;
    match target_os {
        "windows" => {
            write_ico(&source, &directory.join("dataforge.ico"))?;
            return write_installer_images(&source, directory);
        }
        // The packager reads the density from the name, and Linux themes stop at 512.
        "macos" => source.save(directory.join("512x512@2x.png"))?,
        _ => {}
    }
    for size in PNG_SIZES {
        scaled(&source, size).save(directory.join(format!("{size}.png")))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written_for(target_os: &str) -> Vec<(String, u32)> {
        let name = format!("df-icon-{target_os}-{}", std::process::id());
        let directory = std::env::temp_dir().join(name);
        write_package_icons(&directory, target_os).expect("the icons are written");
        let mut files: Vec<_> = fs::read_dir(&directory)
            .expect("the folder exists")
            .map(|entry| {
                let path = entry.expect("the entry is readable").path();
                let name = path.file_name().expect("a file has a name");
                let image = image::open(&path).expect("the icon is an image");
                (name.to_string_lossy().into_owned(), image.width())
            })
            .collect();
        fs::remove_dir_all(&directory).expect("the folder is removed");
        files.sort_by_key(|(name, width)| (*width, name.clone()));
        files
    }

    #[test]
    fn each_system_gets_the_sizes_its_packages_use() {
        let pngs = PNG_SIZES.map(|size| (format!("{size}.png"), size)).to_vec();

        assert_eq!(written_for("linux"), pngs);
        let mut with_retina = pngs;
        with_retina.push(("512x512@2x.png".to_owned(), 1024));
        assert_eq!(written_for("macos"), with_retina);
        // Opening an ICO file gives its largest image.
        let windows = [
            ("dataforge.ico", 256),
            ("banner.bmp", 493),
            ("dialog.bmp", 493),
        ];
        assert_eq!(
            written_for("windows"),
            windows.map(|(name, width)| (name.to_owned(), width))
        );
    }
}
