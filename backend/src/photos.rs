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
/// The most bytes of the pixels that the decode of a photo holds. The pixel
/// cap alone does not bound the memory.
/// - A PNG is decoded whole: width x height x channels x bytes per sample, at
///   up to 8 bytes a pixel. With an alpha channel it took 4.3 MiB for each MB
///   of pixels (658 MiB for 150 MB).
/// - A JPEG is decoded to 3 bytes a pixel at a reduced scale, but only when
///   both sides allow it (see `jpeg_scale`). A JPEG of 3051 x 16383 is
///   decoded at full scale, and took 473 MiB.
///
/// 80 MB is an RGBA image of 20 megapixels at 8 bits, or an RGB one of 26.6
/// megapixels.
pub const MAX_DECODED_BYTES: u64 = 80_000_000;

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

/// The scale at which a JPEG of `w` x `h` is decoded for a web version of
/// `width` px: 1/8, 1/4, 1/2 or 1. It is the smallest scale that keeps both
/// sides at `width` or more (the EXIF rotation can turn the height into the
/// width), else the full scale. Returns the divisor: 8, 4, 2 or 1.
pub fn jpeg_scale(w: u64, h: u64, width: u32) -> u64 {
    let reduce = (w / width as u64).min(h / width as u64);
    [8, 4, 2, 1].into_iter().find(|&s| s <= reduce).unwrap_or(1)
}

/// `Err` when the pixels of a JPEG of `w` x `h`, decoded for a web version of
/// `width` px, are over `MAX_DECODED_BYTES`: 3 bytes a pixel at the scale of
/// `jpeg_scale`.
pub fn check_jpeg_bytes(w: u64, h: u64, width: u32) -> Result<(), String> {
    let scale = jpeg_scale(w, h, width);
    let (sw, sh) = (w.div_ceil(scale), h.div_ceil(scale));
    let bytes = sw.saturating_mul(sh).saturating_mul(3);
    if bytes > MAX_DECODED_BYTES {
        let mb = bytes.div_ceil(1_000_000);
        let max = MAX_DECODED_BYTES / 1_000_000;
        let at = match scale {
            1 => "full scale".to_string(),
            _ => format!("1/{scale} scale"),
        };
        return Err(format!(
            "photo too large for its shape: {w} x {h} pixels is decoded at {at} to {mb} MB of \
             pixels (max {max} MB): send a smaller photo"
        ));
    }
    Ok(())
}

/// `Err` when the decoded pixels of a PNG of this size are over
/// `MAX_DECODED_BYTES`. `pixel_bytes` is channels x bytes per sample.
pub fn check_png_bytes(width: u64, height: u64, pixel_bytes: u64) -> Result<(), String> {
    let pixels = width.saturating_mul(height);
    if pixels.saturating_mul(pixel_bytes) > MAX_DECODED_BYTES {
        let megapixels = pixels as f64 / 1e6;
        let max = MAX_DECODED_BYTES / 1_000_000;
        return Err(format!(
            "PNG too large: {megapixels:.1} megapixels at {pixel_bytes} bytes per pixel (max \
             {max} MB of pixels): send a JPEG or a smaller PNG"
        ));
    }
    Ok(())
}

/// What the header of a photo declares.
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Header {
    pub width: u32,
    pub height: u32,
    /// Of a PNG, the bytes of one decoded pixel: channels x bytes per sample,
    /// as `decode` gives them. None for a JPEG.
    pub png_pixel_bytes: Option<u8>,
}

impl Header {
    /// `Err` with the message of the issue when the photo is over a cap.
    pub fn check(&self) -> Result<(), String> {
        let (w, h) = (self.width as u64, self.height as u64);
        check_pixels(w, h)?;
        match self.png_pixel_bytes {
            Some(bytes) => check_png_bytes(w, h, bytes as u64),
            // The 1920 px version has the largest decode.
            None => check_jpeg_bytes(w, h, WEB_WIDTHS[1]),
        }
    }
}

/// The header of a JPEG or PNG file: of a PNG, the IHDR chunk and whether a
/// tRNS chunk comes before the pixels; of a JPEG, the first SOF segment. None
/// when the file has no such header, or a side of 0. Reads the header only,
/// and skips the other chunks and segments.
pub fn header_size<R: BufRead + Seek>(file: &mut R) -> std::io::Result<Option<Header>> {
    file.rewind()?;
    match read_header_size(file) {
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => Ok(None),
        size => size,
    }
}

fn read_header_size<R: BufRead + Seek>(file: &mut R) -> std::io::Result<Option<Header>> {
    // The next `n` bytes, at the start of the array.
    fn next<R: BufRead>(file: &mut R, n: usize) -> std::io::Result<[u8; 16]> {
        let mut out = [0u8; 16];
        file.read_exact(&mut out[..n])?;
        Ok(out)
    }
    let be = |b: &[u8]| b.iter().fold(0u32, |n, &x| n << 8 | x as u32);
    let sized = |width: u32, height: u32, png_pixel_bytes: Option<u8>| {
        let header = Header {
            width,
            height,
            png_pixel_bytes,
        };
        Ok((width > 0 && height > 0).then_some(header))
    };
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
        // Bit depth, colour type, 3 more bytes, and the CRC.
        let format = next(file, 9)?;
        // The decode gives 8 bits for a palette and for less than 8 bits.
        let (channels, sample) = match (format[1], format[0]) {
            (0, 1 | 2 | 4 | 8) | (3, 1 | 2 | 4 | 8) | (2 | 4 | 6, 8) => (format[1], 1),
            (0 | 2 | 4 | 6, 16) => (format[1], 2),
            _ => return Ok(None),
        };
        // Grey, RGB, palette (as RGB), grey with alpha, RGBA.
        let mut channels = [1, 0, 3, 3, 2, 0, 4][channels as usize];
        // The chunks before the pixels: a tRNS chunk adds an alpha channel.
        loop {
            let chunk = next(file, 8)?;
            match &chunk[4..8] {
                b"IDAT" => break,
                b"IEND" => return Ok(None),
                b"tRNS" if channels != 2 && channels != 4 => channels += 1,
                _ => {}
            }
            // The content and the CRC.
            file.seek_relative(be(&chunk[..4]) as i64 + 4)?;
        }
        return sized(
            be(&chunk[8..12]),
            be(&chunk[12..16]),
            Some(channels * sample),
        );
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
            return sized(be(&frame[3..5]), be(&frame[1..3]), None);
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
    let pixel_bytes = decoder.color_type().bytes_per_pixel();
    check_png_bytes(w as u64, h as u64, pixel_bytes as u64)?;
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
        let (w, h) = (d.width() as u64, d.height() as u64);
        check_pixels(w, h)?;
        check_jpeg_bytes(w, h, width)?;
        d.scale(8 / jpeg_scale(w, h, width) as u8);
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
            let crc = crc32(&data[12..29]);
            data.splice(29..33, crc.to_be_bytes());
            return data;
        }
        // SOF0 or SOF2: marker, length 17 (3 components), precision 8.
        let sof = |x: &[u8]| matches!(x, [0xFF, 0xC0 | 0xC2, 0, 17, 8]);
        let at = data.windows(5).position(sof).unwrap() + 5;
        let size = [(h as u16).to_be_bytes(), (w as u16).to_be_bytes()].concat();
        data.splice(at..at + 4, size);
        data
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = u32::MAX;
        for &byte in data {
            crc ^= byte as u32;
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
            }
        }
        !crc
    }

    /// A PNG of 3 x 2 pixels of a bit depth and a colour type (0 grey, 2 RGB,
    /// 3 palette, 4 grey with alpha, 6 RGBA), with a tRNS chunk or not.
    fn png_of(depth: u8, colour: u8, trns: bool) -> Vec<u8> {
        use std::io::Write;
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8; 4], data: &[u8]| {
            out.extend((data.len() as u32).to_be_bytes());
            let body = [kind, data].concat();
            out.extend(&body);
            out.extend(crc32(&body).to_be_bytes());
        };
        chunk(b"IHDR", &[0, 0, 0, 3, 0, 0, 0, 2, depth, colour, 0, 0, 0]);
        if colour == 3 {
            chunk(b"PLTE", &[10, 20, 30, 40, 50, 60]);
        }
        if trns {
            chunk(b"tRNS", &[0; 6][..[2, 0, 6, 1][colour as usize]]);
        }
        let samples = [1, 0, 3, 1, 2, 0, 4][colour as usize];
        let row = vec![0u8; 1 + (3 * samples * depth as usize).div_ceil(8)];
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(&[row.clone(), row].concat()).unwrap();
        chunk(b"IDAT", &z.finish().unwrap());
        chunk(b"IEND", &[]);
        out
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(w, h, image::Rgba([10, 20, 30, 0]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        png
    }

    fn header(data: &[u8]) -> Option<(u32, u32)> {
        full_header(data).map(|h| (h.width, h.height))
    }

    fn full_header(data: &[u8]) -> Option<Header> {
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

    /// The bytes per pixel that the header check counts are those of the
    /// decoded image, for each format and with a tRNS chunk.
    #[test]
    fn png_pixel_bytes_are_those_of_the_decode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo");
        // (bit depth, colour type, tRNS, bytes per pixel)
        let formats = [
            (1, 0, false, 1),
            (8, 0, false, 1),
            (4, 0, true, 2),
            (16, 0, false, 2),
            (16, 0, true, 4),
            (8, 2, false, 3),
            (8, 2, true, 4),
            (16, 2, false, 6),
            (16, 2, true, 8),
            (2, 3, false, 3),
            (8, 3, true, 4),
            (8, 4, false, 2),
            (16, 4, false, 4),
            (8, 6, false, 4),
            (16, 6, false, 8),
        ];
        for (depth, colour, trns, bytes) in formats {
            let data = png_of(depth, colour, trns);
            let case = format!("{depth} {colour} {trns}");
            let header = full_header(&data).expect(&case);
            assert_eq!((header.width, header.height), (3, 2), "{case}");
            assert_eq!(header.png_pixel_bytes, Some(bytes), "{case}");
            std::fs::write(&path, &data).unwrap();
            let image = decode(&path, 512).expect(&case);
            assert_eq!(image.color().bytes_per_pixel(), bytes, "{case}");
        }
        assert_eq!(full_header(&jpeg(8, 8, 1)).unwrap().png_pixel_bytes, None);
        // A bit depth that the colour type does not have.
        assert_eq!(full_header(&png_of(16, 3, false)), None);
    }

    #[test]
    fn png_decoded_size_limit() {
        // 20 megapixels of RGBA at 8 bits pass, and the same bytes of the
        // other formats.
        assert_eq!(check_png_bytes(10_000, 2666, 3), Ok(()));
        assert_eq!(check_png_bytes(10_000, 2000, 4), Ok(()));
        assert_eq!(check_png_bytes(10_000, 1333, 6), Ok(()));
        assert_eq!(check_png_bytes(10_000, 1000, 8), Ok(()));
        assert!(check_png_bytes(10_000, 2667, 3).is_err());
        assert!(check_png_bytes(10_000, 1334, 6).is_err());
        assert_eq!(
            check_png_bytes(10_000, 1001, 8).unwrap_err(),
            "PNG too large: 10.0 megapixels at 8 bytes per pixel (max 80 MB of pixels): send a \
             JPEG or a smaller PNG"
        );
        assert!(check_png_bytes(u64::MAX, u64::MAX, 8).is_err());

        // The decode refuses the header before the pixels: RGBA at 8 bits.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo");
        std::fs::write(&path, declare(png(8, 8), 10_000, 2001)).unwrap();
        let wanted = "PNG too large: 20.0 megapixels at 4 bytes per pixel (max 80 MB of pixels): \
                      send a JPEG or a smaller PNG";
        for width in WEB_WIDTHS {
            assert_eq!(decode(&path, width).unwrap_err().to_string(), wanted);
            let e = web_version(&path, width, &mut Timing::default()).unwrap_err();
            assert_eq!(e.to_string(), wanted);
        }
        // With a tRNS chunk, an RGB image of 8 bits is decoded to 4 bytes.
        let trns = declare(png_of(8, 2, true), 10_000, 2001);
        std::fs::write(&path, &trns).unwrap();
        assert_eq!(decode(&path, 512).unwrap_err().to_string(), wanted);
        assert_eq!(full_header(&trns).unwrap().check().unwrap_err(), wanted);
    }

    #[test]
    fn jpeg_decoded_size_limit() {
        // The divisor of the scale: both sides stay at the width or more.
        assert_eq!(jpeg_scale(4096, 2048, 512), 4);
        assert_eq!(jpeg_scale(16_000, 16_000, 1920), 8);
        assert_eq!(jpeg_scale(4000, 1000, 1920), 1);
        assert_eq!(jpeg_scale(3840, 13_020, 1920), 2);
        assert_eq!(jpeg_scale(3839, 13_020, 1920), 1);
        // The largest photo of the dataset is decoded at 1/2 scale for the
        // 1920 px version: 4089 x 2461 x 3 bytes, 30.2 MB.
        assert_eq!(jpeg_scale(8177, 4921, 1920), 2);
        assert_eq!(check_jpeg_bytes(8177, 4921, 1920), Ok(()));
        assert_eq!(check_jpeg_bytes(10_000, 5000, 1920), Ok(()));
        assert_eq!(check_jpeg_bytes(7071, 7071, 1920), Ok(()));
        assert_eq!(check_jpeg_bytes(1920, 13_888, 1920), Ok(()));
        assert_eq!(
            check_jpeg_bytes(1920, 13_889, 1920).unwrap_err(),
            "photo too large for its shape: 1920 x 13889 pixels is decoded at full scale to 81 \
             MB of pixels (max 80 MB): send a smaller photo"
        );
        assert_eq!(
            check_jpeg_bytes(13_000, 3839, 1920).unwrap_err(),
            "photo too large for its shape: 13000 x 3839 pixels is decoded at full scale to 150 \
             MB of pixels (max 80 MB): send a smaller photo"
        );
        // A larger web version has a larger decode.
        assert_eq!(
            check_jpeg_bytes(10_000, 5000, 3000).unwrap_err(),
            "photo too large for its shape: 10000 x 5000 pixels is decoded at full scale to 150 \
             MB of pixels (max 80 MB): send a smaller photo"
        );
        // The check of a header is that of the 1920 px version.
        let narrow = declare(jpeg(8, 8, 1), 1920, 16_383);
        let wanted = "photo too large for its shape: 1920 x 16383 pixels is decoded at full scale \
                      to 95 MB of pixels (max 80 MB): send a smaller photo";
        assert_eq!(full_header(&narrow).unwrap().check().unwrap_err(), wanted);
        // The decode refuses the header before the pixels.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo");
        std::fs::write(&path, narrow).unwrap();
        assert_eq!(decode(&path, 1920).unwrap_err().to_string(), wanted);
        let e = web_version(&path, 1920, &mut Timing::default()).unwrap_err();
        assert_eq!(e.to_string(), wanted);
    }

    #[test]
    fn photo_folders() {
        assert!(is_photo("07_fig_setup/fig_setup_X.jpg"));
        assert!(!is_photo("02_fd_curve/fd_curve_X.csv"));
    }
}
