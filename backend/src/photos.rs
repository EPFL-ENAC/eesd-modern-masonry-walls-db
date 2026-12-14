//! WebP web versions of the photos, as `PhotoSink` of the former Python
//! backend made them: `width` px wide at most, never enlarged, upright (EXIF
//! orientation), PNG transparency kept, quality 85.

use std::io::{BufRead, ErrorKind, Seek};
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
/// The most pixels (width x height) that a photo can declare. The largest
/// photo of the dataset is 8177 x 4921 (40.2 megapixels). A small file can
/// declare a far larger image, and the decode then takes the memory of the
/// pod.
pub const MAX_PHOTO_PIXELS: u64 = 50_000_000;

pub type Error = Box<dyn std::error::Error + Send + Sync>;

pub fn is_photo(path: &str) -> bool {
    PHOTO_FOLDERS.contains(&path.split('/').next().unwrap_or(""))
}

/// `Err` when a photo of this declared size is over `MAX_PHOTO_PIXELS`.
pub fn check_pixels(width: u64, height: u64) -> Result<(), String> {
    if width.saturating_mul(height) > MAX_PHOTO_PIXELS {
        let max = MAX_PHOTO_PIXELS / 1_000_000;
        return Err(format!(
            "photo too large: {width} x {height} pixels (max {max} megapixels)"
        ));
    }
    Ok(())
}

/// The (width, height) that the header of a JPEG or PNG file declares: the
/// IHDR chunk of a PNG, the first SOF segment of a JPEG. None when the file
/// has no such header, or a side of 0. Reads the header only, and skips the
/// other JPEG segments.
pub fn header_size<R: BufRead + Seek>(file: &mut R) -> std::io::Result<Option<(u32, u32)>> {
    file.rewind()?;
    match read_header_size(file) {
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => Ok(None),
        size => size,
    }
}

fn read_header_size<R: BufRead + Seek>(file: &mut R) -> std::io::Result<Option<(u32, u32)>> {
    // The next `n` bytes, at the start of the array.
    fn next<R: BufRead>(file: &mut R, n: usize) -> std::io::Result<[u8; 16]> {
        let mut out = [0u8; 16];
        file.read_exact(&mut out[..n])?;
        Ok(out)
    }
    let be = |b: &[u8]| b.iter().fold(0u32, |n, &x| n << 8 | x as u32);
    let sized = |w: u32, h: u32| Ok((w > 0 && h > 0).then_some((w, h)));
    let head = next(file, 2)?;
    if head[..2] == *b"\x89P" {
        if next(file, 6)?[..6] != *b"NG\r\n\x1a\n" {
            return Ok(None);
        }
        // The first chunk: length 13, type IHDR, width, height.
        let chunk = next(file, 16)?;
        if chunk[..8] != *b"\0\0\0\x0dIHDR" {
            return Ok(None);
        }
        return sized(be(&chunk[8..12]), be(&chunk[12..16]));
    }
    if head[..2] != [0xFF, 0xD8] {
        return Ok(None);
    }
    loop {
        // A marker is 0xFF, then a byte that is not 0x00 or 0xFF. As libjpeg,
        // skip the bytes before it.
        while next(file, 1)?[0] != 0xFF {}
        let mut marker = 0xFF;
        while marker == 0xFF {
            marker = next(file, 1)?[0];
        }
        match marker {
            // Stuffed byte, TEM, RSTn: no length.
            0x00 | 0x01 | 0xD0..=0xD7 => continue,
            // End of image or start of scan before a frame header.
            0xD9 | 0xDA => return Ok(None),
            _ => {}
        }
        let length = be(&next(file, 2)?[..2]);
        // SOF0 to SOF15, but DHT (C4), JPG (C8) and DAC (CC): length,
        // precision, height, width.
        if matches!(marker, 0xC0..=0xCF) && ![0xC4, 0xC8, 0xCC].contains(&marker) {
            let frame = next(file, 5)?;
            return sized(be(&frame[3..5]), be(&frame[1..3]));
        }
        let Some(skip) = length.checked_sub(2) else {
            return Ok(None);
        };
        file.seek_relative(skip as i64)?;
    }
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
/// Refuses a photo whose header declares more than `MAX_PHOTO_PIXELS`, before
/// it allocates the pixels.
pub fn decode(path: &Path, width: u32) -> Result<DynamicImage, Error> {
    let mut head = [0u8; 3];
    std::io::Read::read_exact(&mut std::fs::File::open(path)?, &mut head)?;
    if head == [0xFF, 0xD8, 0xFF] {
        return decode_jpeg(path, width);
    }
    let mut decoder = image::ImageReader::open(path)?
        .with_guessed_format()?
        .into_decoder()?;
    let (w, h) = decoder.dimensions();
    check_pixels(w as u64, h as u64)?;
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
        // The size of the header, before the scale and before any pixel.
        check_pixels(d.width() as u64, d.height() as u64)?;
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
        assert_eq!(web(&png(600, 300), 512), (512, 256, true));
    }

    /// `data` with the size of its header set to `w` x `h`: the SOF segment
    /// of a JPEG, the IHDR chunk of a PNG (with its CRC).
    fn declare(mut data: Vec<u8>, w: u32, h: u32) -> Vec<u8> {
        if data.starts_with(b"\x89PNG") {
            data.splice(16..24, [w.to_be_bytes(), h.to_be_bytes()].concat());
            let mut crc = u32::MAX;
            for &byte in &data[12..29] {
                crc ^= byte as u32;
                for _ in 0..8 {
                    crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
                }
            }
            data.splice(29..33, (!crc).to_be_bytes());
            return data;
        }
        // SOF0 or SOF2: marker, length 17 (3 components), precision 8.
        let sof = |x: &[u8]| matches!(x, [0xFF, 0xC0 | 0xC2, 0, 17, 8]);
        let at = data.windows(5).position(sof).unwrap() + 5;
        let size = [(h as u16).to_be_bytes(), (w as u16).to_be_bytes()].concat();
        data.splice(at..at + 4, size);
        data
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(w, h, image::Rgba([10, 20, 30, 0]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        png
    }

    fn header(data: &[u8]) -> Option<(u32, u32)> {
        header_size(&mut std::io::Cursor::new(data)).unwrap()
    }

    #[test]
    fn pixel_limit() {
        // The largest photo of the dataset: 40.2 megapixels.
        assert_eq!(check_pixels(8177, 4921), Ok(()));
        assert_eq!(check_pixels(10_000, 5000), Ok(()));
        assert_eq!(
            check_pixels(10_000, 5001).unwrap_err(),
            "photo too large: 10000 x 5001 pixels (max 50 megapixels)"
        );
        assert!(check_pixels(u64::MAX, u64::MAX).is_err());
    }

    #[test]
    fn header_size_of_real_files() {
        assert_eq!(header(&jpeg(300, 200, 1)), Some((300, 200)));
        assert_eq!(header(&png(600, 300)), Some((600, 300)));
        assert_eq!(
            header(&declare(jpeg(8, 8, 1), 8177, 4921)),
            Some((8177, 4921))
        );
        assert_eq!(header(&declare(png(8, 8), 1 << 31, 7)), Some((1 << 31, 7)));
        // No header, a cut header, a side of 0, another type.
        let cut = jpeg(300, 200, 1);
        let sof = cut
            .windows(2)
            .position(|x| matches!(x, [0xFF, 0xC0 | 0xC2]));
        let sof = sof.unwrap();
        for data in [
            &b""[..],
            b"\xff\xd8\xff",
            &cut[..sof + 6],
            b"RIFF\0\0\0\0WEBPVP8 ",
        ] {
            assert_eq!(header(data), None, "{data:?}");
        }
        assert_eq!(header(&png(8, 8)[..23]), None);
        assert_eq!(header(&declare(jpeg(8, 8, 1), 0, 8)), None);
        assert_eq!(header(&declare(png(8, 8), 8, 0)), None);
    }

    /// The header declares an image that needs 12 GB (JPEG) and 40 GB (PNG)
    /// of pixels: the decode refuses it for its size, before the pixels.
    #[test]
    fn decode_refuses_a_header_over_the_pixel_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo");
        let cases = [
            (declare(jpeg(8, 8, 1), 65500, 65500), "65500 x 65500"),
            (declare(png(8, 8), 100_000, 100_000), "100000 x 100000"),
        ];
        for (data, size) in cases {
            std::fs::write(&path, data).unwrap();
            let wanted = format!("photo too large: {size} pixels (max 50 megapixels)");
            for width in WEB_WIDTHS {
                let e = decode(&path, width).unwrap_err().to_string();
                assert_eq!(e, wanted);
                let e = web_version(&path, width, &mut Timing::default()).unwrap_err();
                assert_eq!(e.to_string(), wanted);
            }
        }
        // The same files with a size under the limit are decoded.
        std::fs::write(&path, declare(jpeg(8, 8, 1), 8, 8)).unwrap();
        assert_eq!(decode(&path, 512).unwrap().width(), 8);
        std::fs::write(&path, declare(png(8, 8), 8, 8)).unwrap();
        assert_eq!(decode(&path, 512).unwrap().width(), 8);
    }

    #[test]
    fn photo_folders() {
        assert!(is_photo("07_fig_setup/fig_setup_X.jpg"));
        assert!(!is_photo("02_fd_curve/fd_curve_X.csv"));
    }
}
