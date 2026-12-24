//! Preview pictures from a registry, drawn again (MGR-013).
//!
//! Anybody can put any bytes where a registry says that a picture is. They are
//! decoded here, by decoders without `unsafe`, with limits that are checked
//! before anything is unpacked. The page only ever gets a new PNG of the pixels:
//! no metadata, no other format, and nothing that a browser could load or run.

use std::io::Cursor;

use image_webp::WebPDecoder;
use png::{BitDepth, ColorType, Compression, Decoder, Encoder, Limits, Transformations};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use crate::bridge::Problem;

/// The code for a picture that is not shown.
pub const PICTURE_REFUSED: &str = "GLINT_DESKTOP_PICTURE_REFUSED";

/// The most pixels in a row or a column. Four bytes for each of them all are
/// 64 MiB.
pub const MAX_SIDE: u32 = 4096;

/// What a decoder may set aside besides the pixels.
const WORK_BYTES: usize = 16 * 1024 * 1024;

struct Pixels {
    width: u32,
    height: u32,
    color: ColorType,
    data: Vec<u8>,
}

/// The PNG, JPEG or WebP picture `bytes` as a new PNG with the same pixels.
///
/// # Errors
///
/// [`PICTURE_REFUSED`] for any other content, a picture that is larger than
/// [`MAX_SIDE`] says, and one that is damaged.
pub fn redraw(bytes: &[u8]) -> Result<Vec<u8>, Problem> {
    let pixels = match bytes {
        [0x89, b'P', b'N', b'G', ..] => png(bytes),
        [0xff, 0xd8, ..] => jpeg(bytes),
        [b'R', b'I', b'F', b'F', ..] => webp(bytes),
        _ => Err(refused("it is not a PNG, JPEG or WebP picture")),
    }?;
    let mut drawn = Vec::new();
    let mut encoder = Encoder::new(&mut drawn, pixels.width, pixels.height);
    encoder.set_color(pixels.color);
    encoder.set_depth(BitDepth::Eight);
    encoder.set_compression(Compression::Fast);
    let mut writer = encoder.write_header().map_err(damaged)?;
    writer.write_image_data(&pixels.data).map_err(damaged)?;
    writer.finish().map_err(damaged)?;
    Ok(drawn)
}

fn png(bytes: &[u8]) -> Result<Pixels, Problem> {
    let limits = Limits { bytes: WORK_BYTES };
    let mut decoder = Decoder::new_with_limits(Cursor::new(bytes), limits);
    decoder.set_transformations(Transformations::normalize_to_color8());
    // Both can be packed far smaller than they are.
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let header = decoder.read_header_info().map_err(damaged)?;
    let (width, height) = (header.width, header.height);
    check_size(width, height)?;
    let mut reader = decoder.read_info().map_err(damaged)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| refused("it is too large"))?;
    let mut data = vec![0; size];
    let frame = reader.next_frame(&mut data).map_err(damaged)?;
    // An animation can have a first picture of another size.
    if (frame.width, frame.height) != (width, height) {
        return Err(refused("it is an animation"));
    }
    data.truncate(frame.buffer_size());
    Ok(Pixels {
        width,
        height,
        color: frame.color_type,
        data,
    })
}

fn jpeg(bytes: &[u8]) -> Result<Pixels, Problem> {
    let options = DecoderOptions::new_safe()
        .set_max_width(MAX_SIDE as usize)
        .set_max_height(MAX_SIDE as usize)
        .jpeg_set_max_metadata_size(WORK_BYTES)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder.decode_headers().map_err(damaged)?;
    let size = decoder
        .info()
        .ok_or_else(|| refused("its size is missing"))?;
    let (width, height) = (u32::from(size.width), u32::from(size.height));
    check_size(width, height)?;
    let data = decoder.decode().map_err(damaged)?;
    Ok(Pixels {
        width,
        height,
        color: ColorType::Rgb,
        data,
    })
}

fn webp(bytes: &[u8]) -> Result<Pixels, Problem> {
    // The picture inside has a size of its own, and room is made for that one.
    for chunk in bytes.windows(18).filter(|chunk| chunk.starts_with(b"VP8 ")) {
        let side =
            |low: usize| u32::from(u16::from_le_bytes([chunk[low], chunk[low + 1]]) & 0x3fff);
        if chunk[11..14] == [0x9d, 0x01, 0x2a] {
            check_size(side(14), side(16))?;
        }
    }
    let mut decoder = WebPDecoder::new(Cursor::new(bytes)).map_err(damaged)?;
    decoder.set_memory_limit(WORK_BYTES);
    if decoder.is_animated() {
        return Err(refused("it is an animation"));
    }
    let (width, height) = decoder.dimensions();
    check_size(width, height)?;
    let size = decoder
        .output_buffer_size()
        .ok_or_else(|| refused("it is too large"))?;
    let mut data = vec![0; size];
    decoder.read_image(&mut data).map_err(damaged)?;
    Ok(Pixels {
        width,
        height,
        color: if decoder.has_alpha() {
            ColorType::Rgba
        } else {
            ColorType::Rgb
        },
        data,
    })
}

fn check_size(width: u32, height: u32) -> Result<(), Problem> {
    if (1..=MAX_SIDE).contains(&width) && (1..=MAX_SIDE).contains(&height) {
        return Ok(());
    }
    Err(refused(&format!(
        "it is {width} x {height} pixels, and at most {MAX_SIDE} x {MAX_SIDE} are shown"
    )))
}

fn damaged(error: impl std::fmt::Display) -> Problem {
    refused(&format!("it is damaged: {error}"))
}

fn refused(why: &str) -> Problem {
    Problem::own(PICTURE_REFUSED, format!("the picture is not shown: {why}"))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use png::{BitDepth, ColorType, Decoder, Encoder};

    use super::{MAX_SIDE, PICTURE_REFUSED, redraw};

    /// 16 x 8 pixels of one red.
    const JPEG: &str = "ffd8ffe000104a46494600010100000100010000ffdb004300100b0c0e0c0a100e0d0e\
        1211101318281a181616183123251d283a333d3c3933383740485c4e404457453738506d51575f626768673e4d\
        71797064785c656763ffdb0043011112121815182f1a1a2f634238426363636363636363636363636363636363\
        636363636363636363636363636363636363636363636363636363636363636363ffc000110800080010030122\
        00021101031101ffc4001500010100000000000000000000000000000005ffc400141001000000000000000000\
        00000000000000ffc4001501010100000000000000000000000000000406ffc400141101000000000000000000\
        00000000000000ffda000c03010002110311003f0090008a87ffd9";
    const WEBP: &str = "52494646340000005745425056503820280000009001009d012a1000080002c04c25a00274\
        ba00039800feed4ddebbc5a51affe7a67f5b7f1ff8c800";

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect()
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut file = Vec::new();
        let mut encoder = Encoder::new(&mut file, width, height);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        encoder
            .add_ztxt_chunk("Comment".to_owned(), "<script>alert(1)</script>".to_owned())
            .unwrap();
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&vec![7; (width * height * 4) as usize])
            .unwrap();
        writer.finish().unwrap();
        file
    }

    /// The size and the first pixel of the PNG that the page would get.
    fn seen(picture: &[u8]) -> (u32, u32, Vec<u8>) {
        let drawn = redraw(picture).unwrap();
        let mut reader = Decoder::new(Cursor::new(&drawn)).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let frame = reader.next_frame(&mut pixels).unwrap();
        pixels.truncate(frame.color_type.samples());
        (frame.width, frame.height, pixels)
    }

    fn refusal(picture: &[u8]) -> String {
        let problem = redraw(picture).unwrap_err();
        assert_eq!(problem.code, PICTURE_REFUSED);
        problem.message
    }

    #[test]
    fn a_picture_is_drawn_again_without_what_else_is_in_it() {
        assert_eq!(seen(&png(3, 2)), (3, 2, vec![7; 4]));
        let drawn = redraw(&png(3, 2)).unwrap();
        assert!(!drawn.windows(4).any(|word| word == b"zTXt"));
        for picture in [JPEG, WEBP] {
            let (width, height, pixel) = seen(&bytes(picture));
            assert_eq!((width, height, pixel.len()), (16, 8, 3));
            assert!(
                pixel[0] > 150 && pixel[1] < 80 && pixel[2] < 90,
                "{pixel:?}"
            );
        }
    }

    #[test]
    fn a_picture_that_is_none_is_refused() {
        for content in [
            b"<svg xmlns='http://www.w3.org/2000/svg'><script/></svg>".as_slice(),
            b"<!doctype html><script>alert(1)</script>",
            b"GIF89a",
            b"",
        ] {
            assert!(refusal(content).contains("not a PNG, JPEG or WebP"));
        }
        // Named like a picture, or cut off.
        refusal(b"\x89PNG\r\n\x1a\n<script>alert(1)</script>");
        for picture in [png(64, 64), bytes(JPEG), bytes(WEBP)] {
            refusal(&picture[..picture.len() / 3]);
        }
    }

    #[test]
    fn a_picture_that_unpacks_to_too_much_is_refused_before_it_is() {
        // A few hundred bytes that say they are 50,000 x 50,000 pixels.
        let mut huge = png(1, 1);
        huge[16..20].copy_from_slice(&50_000_u32.to_be_bytes());
        huge[20..24].copy_from_slice(&50_000_u32.to_be_bytes());
        let crc = crc32(&huge[12..29]);
        huge[29..33].copy_from_slice(&crc.to_be_bytes());
        assert!(refusal(&huge).contains("50000 x 50000"));
        assert!(refusal(&png(MAX_SIDE + 1, 1)).contains("4097 x 1"));

        let mut wide = bytes(WEBP);
        wide[26..28].copy_from_slice(&0x3fff_u16.to_le_bytes());
        assert!(refusal(&wide).contains("16383 x 8"));

        let mut tall = bytes(JPEG);
        let frame = tall
            .windows(2)
            .position(|marker| marker == [0xff, 0xc0])
            .unwrap();
        tall[frame + 5..frame + 7].copy_from_slice(&[0xff, 0xff]);
        refusal(&tall);
    }

    /// The checksum of a PNG chunk.
    fn crc32(data: &[u8]) -> u32 {
        !data.iter().fold(!0, |crc, byte| {
            (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
                (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg())
            })
        })
    }
}
