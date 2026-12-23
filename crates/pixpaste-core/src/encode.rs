//! PNG, JPEG and TIFF encoding on all cores.
//!
//! The picture is cut into strips that are encoded at the same time, by the crates that
//! would encode the whole, and put together as one ordinary file: each format has a place
//! where its compression may start afresh.

use std::io::{Cursor, Write};
use std::sync::atomic::{AtomicUsize, Ordering};

use tiff::encoder::compression::{CompressionAlgorithm, Lzw};
use tiff::encoder::{Compression, Rational, TiffEncoder};
use tiff::tags::{
    CompressionMethod, ExtraSamples, PhotometricInterpretation, ResolutionUnit, SampleFormat, Tag,
};

/// Rows of straight RGBA pixels. When `opaque`, the alpha is not to be read.
#[derive(Clone, Copy)]
pub struct Pixels<'a> {
    pub data: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub opaque: bool,
}

impl<'a> Pixels<'a> {
    fn stride(&self) -> usize {
        self.width as usize * 4
    }

    /// The strips of `rows` rows each, the last maybe of fewer.
    fn strips(self, rows: usize) -> Vec<Self> {
        self.data
            .chunks(rows * self.stride())
            .map(|data| Self {
                data,
                height: (data.len() / self.stride()) as u32,
                ..self
            })
            .collect()
    }

    /// How many rows make a strip worth handing to a core, a multiple of `of`.
    fn strip_rows(&self, of: usize) -> usize {
        const STRIP_BYTES: usize = 512 * 1024;
        STRIP_BYTES.div_ceil(self.stride()).next_multiple_of(of)
    }
}

/// Does `job` for every one of `items`, on as many cores as there are, in their order.
fn on_all_cores<I: Sync, T: Send>(items: &[I], job: impl Fn(&I) -> T + Sync) -> Vec<T> {
    let next = AtomicUsize::new(0);
    // Cores differ in speed, so each takes another item when it is done with one.
    let work = || {
        std::iter::from_fn(|| {
            let i = next.fetch_add(1, Ordering::Relaxed);
            items.get(i).map(|item| (i, job(item)))
        })
        .collect::<Vec<_>>()
    };
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let mut done = std::thread::scope(|scope| {
        let others: Vec<_> = (1..cores.min(items.len()))
            .map(|_| scope.spawn(work))
            .collect();
        let mut done = work();
        for other in others {
            done.extend(other.join().expect("an encoding thread panicked"));
        }
        done
    });
    done.sort_unstable_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, result)| result).collect()
}

/// `rgba` without its alpha.
pub fn strip_alpha(rgba: &[u8], rgb: &mut [u8]) {
    for (to, from) in rgb
        .as_chunks_mut::<3>()
        .0
        .iter_mut()
        .zip(rgba.as_chunks::<4>().0)
    {
        *to = [from[0], from[1], from[2]];
    }
}

/// Encodes as PNG, tagged as sRGB.
pub fn png(pixels: Pixels<'_>, dpi: f64) -> Result<Vec<u8>, String> {
    let strips: Vec<_> = pixels
        .strips(pixels.strip_rows(1))
        .into_iter()
        .enumerate()
        .collect();
    let parts = on_all_cores(&strips, |(i, strip)| png_strip(*strip, *i == 0))
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let row_bytes = pixels.width as usize * if pixels.opaque { 3 } else { 4 } + 1;
    let parts = parts.iter().zip(&strips).map(|(part, (_, strip))| {
        let data = png_data(part).ok_or("the PNG encoder wrote no image data")?;
        Ok((data, strip.height as usize * row_bytes))
    });
    let data = join_zlib(&parts.collect::<Result<Vec<_>, String>>()?)?;

    let mut out = Vec::with_capacity(data.len() + 256);
    let mut encoder = png_encoder(&mut out, pixels);
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    let per_meter = (dpi / 0.0254).round() as u32;
    encoder.set_pixel_dims(Some(png::PixelDimensions {
        xppu: per_meter,
        yppu: per_meter,
        unit: png::Unit::Meter,
    }));
    encoder
        .write_header()
        .and_then(|mut writer| {
            writer.write_chunk(png::chunk::IDAT, &data)?;
            writer.finish()
        })
        .map_err(|e| e.to_string())?;
    Ok(out)
}

fn png_encoder<'a>(
    out: &'a mut Vec<u8>,
    pixels: Pixels<'_>,
) -> png::Encoder<'static, &'a mut Vec<u8>> {
    let mut encoder = png::Encoder::new(out, pixels.width, pixels.height);
    encoder.set_color(if pixels.opaque {
        png::ColorType::Rgb
    } else {
        png::ColorType::Rgba
    });
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    encoder
}

/// A PNG of `strip` alone.
fn png_strip(strip: Pixels<'_>, first: bool) -> Result<Vec<u8>, png::EncodingError> {
    let mut out = Vec::with_capacity(strip.data.len() / 4);
    let mut writer = png_encoder(&mut out, strip).write_header()?;
    let mut stream = writer.stream_writer_with_size(64 * 1024)?;
    let mut rgb = vec![
        0;
        if strip.opaque {
            strip.width as usize * 3
        } else {
            0
        }
    ];
    for (y, row) in strip.data.chunks_exact(strip.stride()).enumerate() {
        // The row above the strip is unknown here, so its first row must not refer to it.
        stream.set_filter(if y == 0 && !first {
            png::Filter::Sub
        } else {
            png::Filter::Adaptive
        });
        if strip.opaque {
            strip_alpha(row, &mut rgb);
            stream.write_all(&rgb)?;
        } else {
            stream.write_all(row)?;
        }
    }
    stream.finish()?;
    writer.finish()?;
    Ok(out)
}

/// The image data of a PNG file, which may be in several chunks.
fn png_data(file: &[u8]) -> Option<Vec<u8>> {
    let mut rest = file.get(8..)?;
    let mut data = Vec::with_capacity(rest.len());
    while let Some((head, after)) = rest.split_first_chunk::<8>() {
        let [a, b, c, d, kind @ ..] = *head;
        let length = u32::from_be_bytes([a, b, c, d]) as usize;
        if kind == *b"IDAT" {
            data.extend_from_slice(after.get(..length)?);
        }
        rest = after.get(length + 4..)?;
    }
    (!data.is_empty()).then_some(data)
}

/// One zlib stream of what `parts` hold one after another, each a stream written by
/// `fdeflate` and the length of what it holds.
///
/// Such a stream is two bytes of header, one block marked as the last, and a checksum. The
/// mark goes from all but the last, and an empty stored block fills up their last byte.
fn join_zlib(parts: &[(Vec<u8>, usize)]) -> Result<Vec<u8>, String> {
    const NOT_FDEFLATE: &str = "the PNG encoder compresses in another way than expected";
    let mut out = Vec::with_capacity(parts.iter().map(|(p, _)| p.len() + 5).sum());
    out.extend_from_slice(&[0x78, 0x01]);
    let mut sum = 1;
    for (i, (part, length)) in parts.iter().enumerate() {
        let (Some(block), Some(checksum)) = (
            part.get(2..part.len().saturating_sub(4)),
            part.last_chunk::<4>(),
        ) else {
            return Err(NOT_FDEFLATE.to_owned());
        };
        // One last block (1) with codes of its own (10), and an end that shows where it is:
        // the code for the end of a block has a one as its last bit, and zeros follow.
        let (Some(first), Some(last)) = (block.first(), block.last()) else {
            return Err(NOT_FDEFLATE.to_owned());
        };
        if first & 0b111 != 0b101 || *last == 0 {
            return Err(NOT_FDEFLATE.to_owned());
        }
        sum = join_adler32(sum, u32::from_be_bytes(*checksum), *length);
        let at = out.len();
        out.extend_from_slice(block);
        if i + 1 < parts.len() {
            out[at] &= !1;
            // Three zero bits begin a stored block; they may take a byte more.
            if last.leading_zeros() < 3 {
                out.push(0);
            }
            out.extend_from_slice(&[0, 0, 0xFF, 0xFF]);
        }
    }
    out.extend_from_slice(&sum.to_be_bytes());
    Ok(out)
}

/// The Adler-32 checksum of two pieces of data from theirs, the second `length` long.
fn join_adler32(first: u32, second: u32, length: usize) -> u32 {
    const BASE: u64 = 65_521;
    let (a1, b1) = (u64::from(first & 0xFFFF), u64::from(first >> 16));
    let (a2, b2) = (u64::from(second & 0xFFFF), u64::from(second >> 16));
    let a = (a1 + a2 + BASE - 1) % BASE;
    let b = (b1 + b2 + (length as u64 % BASE) * (a1 + BASE - 1)) % BASE;
    (b << 16 | a) as u32
}

/// Encodes `pixels`, whose alpha is ignored, as JPEG.
pub fn jpeg(pixels: Pixels<'_>, dpi: f64, quality: u8) -> Result<Vec<u8>, String> {
    let side =
        |v: u32| u16::try_from(v).map_err(|_| format!("JPEG cannot hold a side of {v} pixels"));
    let (width, height) = (side(pixels.width)?, side(pixels.height)?);
    let density = dpi.round() as u16;
    // Colors may be halved in both directions, which makes blocks of 16 x 16.
    let rows = pixels.strip_rows(16);
    let strips = pixels.strips(rows);
    let encode = |strip: &Pixels<'_>| {
        let mut out = Vec::with_capacity(strip.data.len() / 8);
        let mut encoder = jpeg_encoder::Encoder::new(&mut out, quality);
        encoder.set_density(jpeg_encoder::PixelDensity {
            density: (density, density),
            unit: jpeg_encoder::PixelDensityUnit::Inches,
        });
        let (across, down) = match encoder.sampling_factor() {
            jpeg_encoder::SamplingFactor::F_1_1 => (8, 8),
            jpeg_encoder::SamplingFactor::F_2_2 => (16, 16),
            other => return Err(format!("unexpected JPEG sampling {other:?}")),
        };
        // Every strip starts afresh, which a decoder must be told.
        if strips.len() > 1 {
            let blocks = pixels.width.div_ceil(across) as usize * (rows / down);
            let blocks = u16::try_from(blocks).map_err(|e| e.to_string())?;
            encoder.set_restart_interval(blocks);
        }
        encoder
            .encode(
                strip.data,
                width,
                strip.height as u16,
                jpeg_encoder::ColorType::Rgba,
            )
            .map_err(|e| e.to_string())?;
        Ok(out)
    };
    let parts = on_all_cores(&strips, encode)
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;

    let mut out = Vec::with_capacity(parts.iter().map(Vec::len).sum());
    for (i, part) in parts.iter().enumerate() {
        let (size, scan) = jpeg_layout(part).ok_or("the JPEG encoder wrote no scan")?;
        let scan = part
            .get(if i == 0 { 0 } else { scan }..part.len() - 2)
            .ok_or("the JPEG encoder wrote no scan")?;
        if i > 0 {
            out.extend_from_slice(&[0xFF, 0xD0 + ((i - 1) % 8) as u8]);
        }
        out.extend_from_slice(scan);
        if i == 0 {
            out[size..size + 2].copy_from_slice(&height.to_be_bytes());
        }
    }
    out.extend_from_slice(&[0xFF, 0xD9]);
    Ok(out)
}

/// Where the height and the compressed data of a JPEG file with one scan are.
fn jpeg_layout(file: &[u8]) -> Option<(usize, usize)> {
    let mut size = None;
    let mut at = 2;
    loop {
        let marker = *file.get(at + 1)?;
        let length = u16::from_be_bytes([*file.get(at + 2)?, *file.get(at + 3)?]);
        if marker == 0xC0 {
            size = Some(at + 5);
        }
        at += 2 + usize::from(length);
        if marker == 0xDA {
            return Some((size?, at));
        }
    }
}

/// Encodes as TIFF with LZW compression.
pub fn tiff(pixels: Pixels<'_>, dpi: f64) -> Result<Vec<u8>, String> {
    write_tiff(pixels, dpi).map_err(|e| e.to_string())
}

fn write_tiff(pixels: Pixels<'_>, dpi: f64) -> tiff::TiffResult<Vec<u8>> {
    let rows = pixels.strip_rows(1);
    let strips = on_all_cores(&pixels.strips(rows), |strip| {
        let mut out = Vec::with_capacity(strip.data.len() / 2);
        if strip.opaque {
            let mut rgb = vec![0; strip.data.len() / 4 * 3];
            strip_alpha(strip.data, &mut rgb);
            Lzw.write_to(&mut out, &rgb)?;
        } else {
            Lzw.write_to(&mut out, strip.data)?;
        }
        Ok(out)
    })
    .into_iter()
    .collect::<std::io::Result<Vec<_>>>()?;

    let mut out = Cursor::new(Vec::with_capacity(strips.iter().map(Vec::len).sum()));
    let mut encoder = TiffEncoder::new(&mut out)?.with_compression(Compression::Uncompressed);
    let mut file = encoder.image_directory()?;
    let mut offsets = Vec::with_capacity(strips.len());
    let mut lengths = Vec::with_capacity(strips.len());
    for strip in &strips {
        offsets.push(u32::try_from(file.write_data(strip.as_slice())?)?);
        lengths.push(u32::try_from(strip.len())?);
    }
    let samples = if pixels.opaque { 3 } else { 4 };
    let density = Rational {
        n: dpi.round() as u32,
        d: 1,
    };
    file.write_tag(Tag::ImageWidth, pixels.width)?;
    file.write_tag(Tag::ImageLength, pixels.height)?;
    file.write_tag(Tag::BitsPerSample, &[8_u16; 4][..samples])?;
    file.write_tag(Tag::Compression, CompressionMethod::LZW.to_u16())?;
    file.write_tag(
        Tag::PhotometricInterpretation,
        PhotometricInterpretation::RGB.to_u16(),
    )?;
    file.write_tag(Tag::StripOffsets, &offsets[..])?;
    file.write_tag(Tag::SamplesPerPixel, samples as u16)?;
    file.write_tag(Tag::RowsPerStrip, rows as u32)?;
    file.write_tag(Tag::StripByteCounts, &lengths[..])?;
    file.write_tag(Tag::XResolution, density.clone())?;
    file.write_tag(Tag::YResolution, density)?;
    file.write_tag(Tag::ResolutionUnit, ResolutionUnit::Inch.to_u16())?;
    if !pixels.opaque {
        // Not multiplied into the colors, which RGBA alone does not say.
        file.write_tag(
            Tag::ExtraSamples,
            &[ExtraSamples::UnassociatedAlpha.to_u16()][..],
        )?;
    }
    file.write_tag(
        Tag::SampleFormat,
        &[SampleFormat::Uint.to_u16(); 4][..samples],
    )?;
    file.finish()?;
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Flat areas, edges and noise, `strips` strips high and then some.
    fn picture(width: u32, strips: usize, opaque: bool) -> (Vec<u8>, u32) {
        let one = Pixels {
            data: &[],
            width,
            height: 0,
            opaque,
        };
        let height = (one.strip_rows(16) * strips + 7) as u32;
        let mut seed = 1u32;
        let data = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let alpha = if opaque { 255 } else { (y % 256) as u8 };
                match (x / 64 + y / 64) % 3 {
                    0 => [30, 32, 40, alpha],
                    1 => [x as u8, y as u8, (x + y) as u8, alpha],
                    _ => [(seed >> 24) as u8, (seed >> 16) as u8, 9, alpha],
                }
            })
            .collect();
        (data, height)
    }

    /// Every size of the last byte of a strip, and both color types.
    #[test]
    fn png_of_many_strips_decodes_to_the_same_pixels() {
        for (width, strips) in [(1, 0), (700, 0), (701, 3), (702, 5), (703, 9), (2940, 4)] {
            for opaque in [true, false] {
                let (data, height) = picture(width, strips, opaque);
                let pixels = Pixels {
                    data: &data,
                    width,
                    height,
                    opaque,
                };
                let file = png(pixels, 144.0).unwrap();
                let mut decoder = png::Decoder::new(Cursor::new(file));
                decoder.ignore_checksums(false);
                let mut reader = decoder.read_info().unwrap();
                let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
                reader.next_frame(&mut decoded).unwrap();
                reader.finish().unwrap();
                if opaque {
                    let mut rgb = vec![0; data.len() / 4 * 3];
                    strip_alpha(&data, &mut rgb);
                    assert!(decoded == rgb, "{width}x{height}");
                } else {
                    assert!(decoded == data, "{width}x{height}");
                }
            }
        }
    }

    #[test]
    fn a_stream_that_is_not_from_fdeflate_is_refused() {
        let stored = vec![0x78, 0x01, 1, 1, 0, 0xFE, 0xFF, 7, 0, 8, 0, 8];
        assert!(join_zlib(&[(stored, 1)]).is_err());
        assert!(join_zlib(&[(vec![0x78], 1)]).is_err());
    }

    #[test]
    fn tiff_of_many_strips_decodes_to_the_same_pixels() {
        for opaque in [true, false] {
            let (data, height) = picture(700, 4, opaque);
            let pixels = Pixels {
                data: &data,
                width: 700,
                height,
                opaque,
            };
            let file = tiff(pixels, 144.0).unwrap();
            let mut decoder = tiff::decoder::Decoder::new(Cursor::new(file)).unwrap();
            let tiff::decoder::DecodingResult::U8(decoded) = decoder.read_image().unwrap() else {
                panic!("8-bit samples expected");
            };
            if opaque {
                let mut rgb = vec![0; data.len() / 4 * 3];
                strip_alpha(&data, &mut rgb);
                assert!(decoded == rgb);
            } else {
                assert!(decoded == data);
            }
        }
    }

    /// The strips decode to what the encoder makes of the whole, to the last pixel.
    #[test]
    fn jpeg_of_many_strips_decodes_as_one_encoded_whole() {
        let decode = |file: &[u8]| {
            let mut decoder = jpeg_decoder::Decoder::new(file);
            let pixels = decoder.decode().unwrap();
            let info = decoder.info().unwrap();
            (pixels, info.width, info.height)
        };
        for (quality, strips) in [(92, 10), (75, 10), (92, 0)] {
            let (data, height) = picture(701, strips, true);
            let pixels = Pixels {
                data: &data,
                width: 701,
                height,
                opaque: true,
            };
            let mut whole = Vec::new();
            jpeg_encoder::Encoder::new(&mut whole, quality)
                .encode(&data, 701, height as u16, jpeg_encoder::ColorType::Rgba)
                .unwrap();
            let file = jpeg(pixels, 144.0, quality).unwrap();
            assert!(decode(&file) == decode(&whole), "quality {quality}");
        }
    }
}
