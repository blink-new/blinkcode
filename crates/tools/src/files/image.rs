//! Pictures, in a size and a form every model takes.

use std::io::Cursor;

use base64::{Engine, engine::general_purpose::STANDARD};
use blinkcode_api::ToolOutput;
use blinkcode_protocol::ToolContent;
use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, codecs::jpeg::JpegEncoder,
    imageops::FilterType,
};
use serde_json::json;

/// Providers refuse more than 5 MB of Base64.
const LARGEST: usize = 3_600_000;
/// 120 megapixels take 480 MB while they are made smaller.
const MOST_PIXELS: u64 = 120_000_000;

pub struct Picture {
    pub media_type: &'static str,
    pub bytes: Vec<u8>,
    pub size: (u32, u32),
    pub was: (u32, u32),
}

impl Picture {
    pub fn output(self, name: &str) -> ToolOutput {
        let (width, height) = self.was;
        let mut text = format!("{name}: picture, {width}×{height}");
        if self.size != self.was {
            text.push_str(&format!(", shown at {}×{}", self.size.0, self.size.1));
        }
        let display = Some(json!({"summary": format!("picture, {width}×{height}")}));
        ToolOutput {
            content: vec![ToolContent::Text { text }, self.content()],
            display,
            ..ToolOutput::default()
        }
    }

    pub fn content(self) -> ToolContent {
        ToolContent::Image { media_type: self.media_type.to_owned(), data: STANDARD.encode(self.bytes) }
    }
}

/// Decoding and writing it again shows a damaged file before a provider does, and leaves out
/// what a camera noted about time and place.
pub fn prepare(bytes: &[u8], side: u32) -> Result<Picture, String> {
    let broken = |error: image::ImageError| format!("is a picture that can't be read: {error}");
    let reader = || ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string());
    let (width, height) = reader()?.into_dimensions().map_err(broken)?;
    if u64::from(width) * u64::from(height) > MOST_PIXELS {
        return Err(format!("is too large: {width}×{height} pixels. Make a smaller copy with a command."));
    }
    let mut reader = reader()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(1 << 30);
    reader.limits(limits);
    let is_photo = reader.format() == Some(ImageFormat::Jpeg);
    let mut decoder = reader.into_decoder().map_err(broken)?;
    let orientation = decoder.orientation().map_err(broken)?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(broken)?;
    picture.apply_orientation(orientation);
    let was = (picture.width(), picture.height());

    if was.0.max(was.1) > side {
        picture = picture.resize(side, side, FilterType::Triangle);
    }
    let mut is_photo = is_photo;
    loop {
        let (media_type, bytes) =
            if is_photo { ("image/jpeg", jpeg(&picture)) } else { ("image/png", png(&picture)) };
        let bytes = bytes.map_err(broken)?;
        if bytes.len() <= LARGEST {
            return Ok(Picture { media_type, bytes, size: (picture.width(), picture.height()), was });
        }
        // Noise makes a large PNG. As a photo it is small.
        if is_photo {
            let side = picture.width().max(picture.height()) * 3 / 4;
            picture = picture.resize(side, side, FilterType::Triangle);
        }
        is_photo = true;
    }
}

fn png(picture: &DynamicImage) -> image::ImageResult<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    // Sixteen bits a color are twice the size and look the same.
    let plain = if picture.color().has_alpha() {
        DynamicImage::ImageRgba8(picture.to_rgba8())
    } else {
        DynamicImage::ImageRgb8(picture.to_rgb8())
    };
    plain.write_to(&mut out, ImageFormat::Png)?;
    Ok(out.into_inner())
}

fn jpeg(picture: &DynamicImage) -> image::ImageResult<Vec<u8>> {
    let mut out = Vec::new();
    let flat = if picture.color().has_alpha() {
        let mut white =
            image::RgbaImage::from_pixel(picture.width(), picture.height(), image::Rgba([255; 4]));
        image::imageops::overlay(&mut white, &picture.to_rgba8(), 0, 0);
        DynamicImage::ImageRgba8(white).to_rgb8()
    } else {
        picture.to_rgb8()
    };
    JpegEncoder::new_with_quality(&mut out, 85).encode_image(&flat)?;
    Ok(out)
}
