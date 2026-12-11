//! WebP web versions of the photos, as `PhotoSink` of the former Python
//! backend made them: `width` px wide at most, never enlarged, upright (EXIF
//! orientation), PNG transparency kept, quality 85.

use std::path::Path;
use std::time::{Duration, Instant};

use fast_image_resize::{FilterType, ResizeAlg, ResizeOptions, Resizer};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, RgbImage};

pub const WEB_WIDTHS: [u32; 2] = [512, 1920];
pub const PHOTO_FOLDERS: [&str; 4] = [
    "07_fig_setup",
    "08_fig_failmode",
    "09_fig_materials",
    "10_fig_cracks",
];
pub const PHOTO_TYPES: [&str; 3] = ["jpg", "jpeg", "png"];
const WEBP_QUALITY: f32 = 85.0;

pub type Error = Box<dyn std::error::Error + Send + Sync>;

pub fn is_photo(path: &str) -> bool {
    PHOTO_FOLDERS.contains(&path.split('/').next().unwrap_or(""))
}

/// Time spent in each step, summed over the photos of a request.
#[derive(Default, Debug)]
pub struct Timing {
    pub decode: Duration,
    pub resize: Duration,
    pub encode: Duration,
}

/// The photo at `path` as WebP, `width` px wide at most.
pub fn web_version(path: &Path, width: u32, t: &mut Timing) -> Result<Vec<u8>, Error> {
    let start = Instant::now();
    let image = decode(path, width)?;
    t.decode += start.elapsed();
    Ok(encode(&shrink(image, width, t), t))
}

/// Decode at the smallest JPEG scale whose both sides stay at least `width`
/// (Pillow's `draft(None, (width, width))`: both sides, because the EXIF
/// rotation can turn the height into the width). Then turn it upright.
pub fn decode(path: &Path, width: u32) -> Result<DynamicImage, Error> {
    let mut head = [0u8; 3];
    std::io::Read::read_exact(&mut std::fs::File::open(path)?, &mut head)?;
    if head == [0xFF, 0xD8, 0xFF] {
        return decode_jpeg(path, width);
    }
    let mut decoder = image::ImageReader::open(path)?
        .with_guessed_format()?
        .into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image)
}

fn decode_jpeg(path: &Path, width: u32) -> Result<DynamicImage, Error> {
    let path = path.to_path_buf();
    // libjpeg reports errors by unwinding: catch them here.
    let decoded = std::panic::catch_unwind(move || -> Result<_, Error> {
        let mut d =
            mozjpeg::Decompress::with_markers(&[mozjpeg::Marker::APP(1)]).from_path(&path)?;
        let reduce = (d.width() / width as usize).min(d.height() / width as usize);
        let scale = [8, 4, 2, 1].into_iter().find(|&s| s <= reduce).unwrap_or(1);
        d.scale(8 / scale as u8);
        let orientation = d
            .markers()
            .find_map(|m| exif_orientation(m.data))
            .unwrap_or(1);
        if d.color_space() == mozjpeg::ColorSpace::JCS_CMYK
            || d.color_space() == mozjpeg::ColorSpace::JCS_YCCK
        {
            return Err("CMYK JPEG photos are not supported".into());
        }
        let mut d = d.rgb()?;
        let (w, h) = (d.width() as u32, d.height() as u32);
        let pixels = d.read_scanlines::<u8>()?;
        d.finish()?;
        let rgb = RgbImage::from_raw(w, h, pixels).ok_or("bad JPEG size")?;
        Ok((rgb, orientation))
    })
    .map_err(|e| match e.downcast_ref::<String>() {
        Some(m) => format!("could not decode JPEG: {m}"),
        None => "could not decode JPEG".into(),
    })??;
    let (rgb, orientation) = decoded;
    let mut image = DynamicImage::ImageRgb8(rgb);
    if let Some(o) = Orientation::from_exif(orientation) {
        image.apply_orientation(o);
    }
    Ok(image)
}

/// The EXIF orientation of an APP1 segment, if it holds one.
fn exif_orientation(app1: &[u8]) -> Option<u8> {
    let tiff = app1.strip_prefix(b"Exif\0\0")?;
    let exif = exif::Reader::new().read_raw(tiff.to_vec()).ok()?;
    let field = exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY)?;
    field.value.get_uint(0).and_then(|v| u8::try_from(v).ok())
}

/// `image` resized to `width` px wide if it is wider (Lanczos, as Pillow),
/// with an alpha channel only if it has one. `fast_image_resize` works on
/// 8-bit pixels: the resize of the `image` crate goes through an f32 RGBA
/// copy, 16 bytes a pixel, which doubled the peak memory of a request.
pub fn shrink(image: DynamicImage, width: u32, t: &mut Timing) -> DynamicImage {
    let start = Instant::now();
    let image = if image.color().has_alpha() {
        DynamicImage::ImageRgba8(image.into_rgba8())
    } else {
        DynamicImage::ImageRgb8(image.into_rgb8())
    };
    let (w, h) = (image.width(), image.height());
    let out = if w > width {
        // Python's round(): half to even.
        let height = ((h as f64 * width as f64 / w as f64).round_ties_even() as u32).max(1);
        let mut out = DynamicImage::new(width, height, image.color());
        let lanczos = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));
        Resizer::new()
            .resize(&image, &mut out, &lanczos)
            .expect("same pixel type");
        out
    } else {
        image
    };
    t.resize += start.elapsed();
    out
}

pub fn encode(image: &DynamicImage, t: &mut Timing) -> Vec<u8> {
    let start = Instant::now();
    let (w, h) = (image.width(), image.height());
    let encoder = match image {
        DynamicImage::ImageRgba8(px) => webp::Encoder::from_rgba(px, w, h),
        DynamicImage::ImageRgb8(px) => webp::Encoder::from_rgb(px, w, h),
        _ => unreachable!("shrink() returns RGB or RGBA"),
    };
    let out = encoder.encode(WEBP_QUALITY).to_vec();
    t.encode += start.elapsed();
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A JPEG of `w` x `h` with an EXIF orientation tag.
    pub(crate) fn jpeg(w: usize, h: usize, orientation: u8) -> Vec<u8> {
        let mut c = mozjpeg::Compress::new(mozjpeg::ColorSpace::JCS_RGB);
        c.set_size(w, h);
        let mut c = c.start_compress(Vec::new()).unwrap();
        // Minimal little-endian TIFF with one IFD entry: Orientation (0x0112).
        let mut app1 = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
        app1.extend([orientation, 0, 0, 0, 0, 0, 0, 0]);
        c.write_marker(mozjpeg::Marker::APP(1), &app1);
        c.write_scanlines(&vec![128u8; w * h * 3]).unwrap();
        c.finish().unwrap()
    }

    fn size(webp: &[u8]) -> (u32, u32, bool) {
        let image = webp::Decoder::new(webp).decode().unwrap();
        (image.width(), image.height(), image.is_alpha())
    }

    fn web(data: &[u8], width: u32) -> (u32, u32, bool) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo");
        std::fs::write(&path, data).unwrap();
        size(&web_version(&path, width, &mut Timing::default()).unwrap())
    }

    #[test]
    fn jpeg_is_shrunk_never_enlarged() {
        let data = jpeg(4000, 1000, 1);
        assert_eq!(web(&data, 1920), (1920, 480, false));
        assert_eq!(web(&data, 512), (512, 128, false));
        assert_eq!(web(&jpeg(300, 200, 1), 512), (300, 200, false));
    }

    #[test]
    fn exif_orientation_turns_the_photo_upright() {
        // Orientation 6: rotate 90 degrees, so the width becomes 1000.
        let data = jpeg(4000, 1000, 6);
        assert_eq!(web(&data, 1920), (1000, 4000, false));
        assert_eq!(web(&data, 512), (512, 2048, false));
    }

    #[test]
    fn reduced_scale_decode_keeps_both_sides_over_width() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.jpg");
        std::fs::write(&path, jpeg(4096, 2048, 1)).unwrap();
        // min(4096, 2048) / 512 = 4: decoded at 1/4.
        let image = decode(&path, 512).unwrap();
        assert_eq!((image.width(), image.height()), (1024, 512));
    }

    #[test]
    fn png_keeps_transparency() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(600, 300, image::Rgba([10, 20, 30, 0]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        assert_eq!(web(&png, 512), (512, 256, true));
    }

    #[test]
    fn photo_folders() {
        assert!(is_photo("07_fig_setup/fig_setup_X.jpg"));
        assert!(!is_photo("02_fd_curve/fd_curve_X.csv"));
    }
}
