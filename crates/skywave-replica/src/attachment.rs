//! Preparing an image a user attaches to a message, and storing the result
//! under the data dir by its sha256.
//!
//! What gets uploaded is the prepared image, not the picked file: shrunk so
//! the long side is at most [`MAX_SIDE`], and re-encoded so that what the
//! file carried (EXIF GPS, a device serial) never leaves the device. The
//! rules, in order:
//!
//! - The type is sniffed from the bytes ([`ImageType::sniff`]). Anything but
//!   PNG, JPEG, GIF or WEBP is [`AttachRefusal::NotAnImage`].
//! - A GIF passes through unchanged when it is under the cap: resizing an
//!   animated GIF would turn it into a still.
//! - Anything else is decoded, a JPEG's EXIF orientation is applied, and the
//!   image is shrunk to [`MAX_SIDE`] (Lanczos3, aspect kept, never up).
//! - A PNG stays PNG. Its original bytes are kept when it was not shrunk and
//!   they are no larger than the re-encode; those bytes keep any ancillary
//!   chunks the re-encode drops. A JPEG or WEBP becomes a JPEG at
//!   [`JPEG_QUALITY`] with its alpha flattened onto white: the `image` crate
//!   has no lossy WEBP encoder, and a JPEG always leaves re-encoded.
//! - A result over [`ATTACHMENT_MAX_BYTES`] is [`AttachRefusal::TooLarge`].
//!
//! [`store`] writes the prepared bytes to `<data>/attachments/<sha256 hex>`.
//! It lives in core so the TUI's future `/attach <path>` follows the same
//! rules. A file that is not an image is not prepared at all: [`store_attachment_file`]
//! copies it there as it is. [`attach`] does the one or the other, by the bytes.

use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io::{self, Cursor, Read};
use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::imageops::{self, FilterType};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Rgba, RgbaImage};
use skywave_proto::limits::ATTACHMENT_MAX_BYTES;
use skywave_proto::{ContentHash, ImageType};
use uuid::Uuid;

use crate::identity::{sync_dir, write_private};
use crate::model::{AttachedFile, AttachedImage};

/// The longest side, in pixels, an attached image keeps.
pub(crate) const MAX_SIDE: u32 = 1568;
/// The quality of the JPEG a JPEG or WEBP attachment becomes.
pub(crate) const JPEG_QUALITY: u8 = 85;

/// An image ready to upload: the bytes that will be sent, and what they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Prepared {
    /// What is uploaded and stored.
    pub bytes: Vec<u8>,
    /// The type of `bytes`, which may differ from the picked file's.
    pub media_type: ImageType,
    /// The hash of `bytes`: the file's name in the attachment store.
    pub sha256: ContentHash,
    /// `bytes.len()`.
    pub size: u64,
    /// The width of the image in `bytes`.
    pub width: u32,
    /// The height of the image in `bytes`.
    pub height: u32,
}

impl Prepared {
    /// The image this prepared one is, as a draft keeps it.
    pub(crate) fn attached(&self) -> AttachedImage {
        AttachedImage {
            sha256: self.sha256,
            media_type: self.media_type,
            size: self.size,
            width: self.width,
            height: self.height,
        }
    }
}

/// Why an image cannot be attached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachRefusal {
    /// Not PNG, JPEG, GIF or WEBP.
    NotAnImage,
    /// Over [`ATTACHMENT_MAX_BYTES`] still; `bytes` is its size then.
    TooLarge { bytes: u64 },
    /// Of a supported type, but it does not decode (or, not expected, does
    /// not re-encode).
    Unreadable,
}

impl fmt::Display for AttachRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAnImage => f.write_str("not an image"),
            Self::TooLarge { bytes } => write!(
                f,
                "image too large ({:.1} MB; at most {:.2} MB)",
                *bytes as f64 / 1_000_000.0,
                ATTACHMENT_MAX_BYTES as f64 / 1_000_000.0
            ),
            Self::Unreadable => f.write_str("the image could not be read"),
        }
    }
}

impl std::error::Error for AttachRefusal {}

/// Where an attachment's bytes come from.
#[derive(Clone, PartialEq, Eq)]
pub enum AttachSource {
    /// A file the picker or a drop named: an image or any other file.
    File(PathBuf),
    /// Bytes a paste or a keyboard insert carried: always an image.
    Bytes(Vec<u8>),
}

/// The bytes are not printed: a picture can be megabytes.
impl fmt::Debug for AttachSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(path) => write!(f, "File({})", path.display()),
            Self::Bytes(bytes) => write!(f, "Bytes({} bytes)", bytes.len()),
        }
    }
}

/// What a draft keeps of an attachment that is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attached {
    Image(AttachedImage),
    File(AttachedFile),
}

/// Why nothing was stored of an [`AttachSource`].
#[derive(Debug, thiserror::Error)]
pub enum AttachFailure {
    #[error("the file could not be read: {0}")]
    FileUnreadable(String),
    #[error("the file has no usable name")]
    FileUnnamed,
    #[error("the file could not be saved: {0}")]
    FileNotSaved(String),
    #[error("the image could not be read: {0}")]
    ImageUnreadable(String),
    #[error(transparent)]
    ImageRefused(#[from] AttachRefusal),
    #[error("the image could not be saved: {0}")]
    ImageNotSaved(String),
}

/// Most bytes read from a file to tell an image by its header.
const HEAD_LEN: u64 = 16;

/// Stores `source` under `data_dir`: an image, told by its bytes, as
/// [`prepare`] makes it, and any other file as it is, under its name. Blocks: an
/// image takes 50-400 ms of CPU.
pub fn attach(data_dir: &Path, source: AttachSource) -> Result<Attached, AttachFailure> {
    let path = match source {
        AttachSource::File(path) => path,
        AttachSource::Bytes(bytes) => return attach_image(data_dir, &bytes),
    };
    let head =
        file_head(&path).map_err(|error| AttachFailure::FileUnreadable(error.to_string()))?;
    if ImageType::sniff(&head).is_some() {
        let bytes =
            fs::read(&path).map_err(|error| AttachFailure::ImageUnreadable(error.to_string()))?;
        return attach_image(data_dir, &bytes);
    }
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(AttachFailure::FileUnnamed)?
        .to_owned();
    let (sha256, size) = store_attachment_file(data_dir, &path)
        .map_err(|error| AttachFailure::FileNotSaved(error.to_string()))?;
    Ok(Attached::File(AttachedFile {
        sha256,
        name,
        size,
        replace: None,
    }))
}

fn attach_image(data_dir: &Path, bytes: &[u8]) -> Result<Attached, AttachFailure> {
    let prepared = prepare(bytes)?;
    store(data_dir, &prepared).map_err(|error| AttachFailure::ImageNotSaved(error.to_string()))?;
    Ok(Attached::Image(prepared.attached()))
}

/// The first bytes of the file at `path`, at most [`HEAD_LEN`] of them.
fn file_head(path: &Path) -> io::Result<Vec<u8>> {
    let mut head = Vec::new();
    fs::File::open(path)?
        .take(HEAD_LEN)
        .read_to_end(&mut head)?;
    Ok(head)
}

/// Prepares the picked or pasted image `bytes` for upload; the module docs
/// give the rules.
pub(crate) fn prepare(bytes: &[u8]) -> Result<Prepared, AttachRefusal> {
    let sniffed = ImageType::sniff(bytes).ok_or(AttachRefusal::NotAnImage)?;
    let (media_type, width, height, out) = match sniffed {
        // Animated GIFs pass through whole, so the header is all that is read.
        ImageType::Gif => {
            ensure_within_cap(bytes.len())?;
            let (width, height) = gif_dimensions(bytes)?;
            (ImageType::Gif, width, height, bytes.to_vec())
        }
        ImageType::Png | ImageType::Jpeg | ImageType::Webp => {
            let decoded = decode(bytes, sniffed)?;
            let shrink = decoded.width().max(decoded.height()) > MAX_SIDE;
            let image = if shrink {
                decoded.resize(MAX_SIDE, MAX_SIDE, FilterType::Lanczos3)
            } else {
                decoded
            };
            let (media_type, out) = match sniffed {
                ImageType::Png => {
                    let reencoded = encode_png(&image)?;
                    let original = !shrink && bytes.len() <= reencoded.len();
                    (
                        ImageType::Png,
                        if original { bytes.to_vec() } else { reencoded },
                    )
                }
                _ => (ImageType::Jpeg, encode_jpeg(&image)?),
            };
            (media_type, image.width(), image.height(), out)
        }
    };
    ensure_within_cap(out.len())?;
    Ok(Prepared {
        sha256: ContentHash::of(&out),
        size: out.len() as u64,
        bytes: out,
        media_type,
        width,
        height,
    })
}

/// Where the attachments are kept under `data_dir`.
pub fn attachment_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("attachments")
}

/// Where the attachment with `sha256` is kept under `data_dir`.
pub fn attachment_path(data_dir: &Path, sha256: ContentHash) -> PathBuf {
    attachment_dir(data_dir).join(sha256.to_hex())
}

/// Stores `prepared` under `data_dir` by its sha256 and returns its path. A
/// file already there is left alone: its name is its content's hash. A new
/// one is written whole or not at all: to a temporary file, flushed, renamed
/// into place, and the rename flushed.
pub(crate) fn store(data_dir: &Path, prepared: &Prepared) -> io::Result<PathBuf> {
    let dir = attachment_dir(data_dir);
    fs::create_dir_all(&dir)?;
    let path = attachment_path(data_dir, prepared.sha256);
    if path.exists() {
        return Ok(path);
    }
    let temp = dir.join(format!(".tmp-{}", Uuid::new_v4()));
    let written = write_private(&temp, &prepared.bytes).and_then(|()| fs::rename(&temp, &path));
    if let Err(err) = written {
        // Best effort: the write's error is the one the caller needs.
        let _ = fs::remove_file(&temp);
        return Err(err);
    }
    sync_dir(&dir)?;
    Ok(path)
}

/// Copies the non-image file `source` into the attachment directory under
/// `data_dir`, by its sha256, and returns that hash and the bytes copied. The
/// copy is streamed, never held whole in memory, and is written whole or not
/// at all, as [`store`] writes an image. A copy already there is left alone.
pub fn store_attachment_file(data_dir: &Path, source: &Path) -> io::Result<(ContentHash, u64)> {
    let dir = attachment_dir(data_dir);
    fs::create_dir_all(&dir)?;
    let temp = dir.join(format!(".tmp-{}", Uuid::new_v4()));
    let stored = copy_private(source, &temp).and_then(|size| {
        let hash = ContentHash::read(fs::File::open(&temp)?)?;
        let path = attachment_path(data_dir, hash);
        if path.exists() {
            fs::remove_file(&temp)?;
        } else {
            fs::rename(&temp, &path)?;
        }
        Ok((hash, size))
    });
    match stored {
        Ok(stored) => {
            sync_dir(&dir)?;
            Ok(stored)
        }
        Err(err) => {
            // Best effort: the copy's error is the one the caller needs.
            let _ = fs::remove_file(&temp);
            Err(err)
        }
    }
}

/// Copies `source` to a new file at `to`, readable only by its owner where
/// the platform allows it, and flushes it. Returns the bytes copied.
fn copy_private(source: &Path, to: &Path) -> io::Result<u64> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(to)?;
    let size = io::copy(&mut fs::File::open(source)?, &mut file)?;
    file.sync_all()?;
    Ok(size)
}

/// Removes the file of the attachment `sha256` under `data_dir`. A file
/// already gone is no error; a failure is logged, since the caller has
/// already dropped the image's row.
pub(crate) fn remove(data_dir: &Path, sha256: ContentHash) {
    remove_file(&attachment_path(data_dir, sha256));
}

/// Removes every file in the attachment directory under `data_dir` whose
/// name is not a hash in `keep`: files without a row, and the `.tmp-*` files
/// a store left when it was cut off. A directory not there yet is no error;
/// a failure is logged.
pub(crate) fn sweep(data_dir: &Path, keep: &HashSet<ContentHash>) {
    let dir = attachment_dir(data_dir);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return,
        Err(error) => {
            tracing::warn!(%error, "cannot list the attachment files");
            return;
        }
    };
    for entry in entries {
        match entry {
            Ok(entry) => {
                let kept = entry
                    .file_name()
                    .to_str()
                    .and_then(|name| name.parse::<ContentHash>().ok())
                    .is_some_and(|hash| keep.contains(&hash));
                if !kept {
                    remove_file(&entry.path());
                }
            }
            Err(error) => tracing::warn!(%error, "cannot list the attachment files"),
        }
    }
}

fn remove_file(path: &Path) {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "cannot remove an attachment file");
        }
    }
}

fn ensure_within_cap(len: usize) -> Result<(), AttachRefusal> {
    let bytes = len as u64;
    if bytes > ATTACHMENT_MAX_BYTES {
        Err(AttachRefusal::TooLarge { bytes })
    } else {
        Ok(())
    }
}

/// Decodes `bytes` as `media_type`, under the image crate's default limits,
/// which bound a decompression bomb. A JPEG's EXIF orientation is applied
/// here: the API does not read the tag, so the pixels must already be upright.
fn decode(bytes: &[u8], media_type: ImageType) -> Result<DynamicImage, AttachRefusal> {
    let mut decoder = ImageReader::with_format(Cursor::new(bytes), format_of(media_type))
        .into_decoder()
        .map_err(|_| AttachRefusal::Unreadable)?;
    let orientation = match media_type {
        ImageType::Jpeg => decoder
            .orientation()
            .map_err(|_| AttachRefusal::Unreadable)?,
        _ => Orientation::NoTransforms,
    };
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| AttachRefusal::Unreadable)?;
    image.apply_orientation(orientation);
    Ok(image)
}

/// A GIF's size from its header, without decoding its frames.
fn gif_dimensions(bytes: &[u8]) -> Result<(u32, u32), AttachRefusal> {
    let decoder = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Gif)
        .into_decoder()
        .map_err(|_| AttachRefusal::Unreadable)?;
    Ok(decoder.dimensions())
}

/// A JPEG of `image`, flattened onto white because JPEG has no alpha. The
/// encoder writes no EXIF, so the source's metadata does not come along.
fn encode_jpeg(image: &DynamicImage) -> Result<Vec<u8>, AttachRefusal> {
    let white = Rgba([255, 255, 255, 255]);
    let mut canvas = RgbaImage::from_pixel(image.width(), image.height(), white);
    imageops::overlay(&mut canvas, &image.to_rgba8(), 0, 0);
    let opaque = DynamicImage::ImageRgba8(canvas).to_rgb8();
    let mut out = Vec::new();
    DynamicImage::ImageRgb8(opaque)
        .write_with_encoder(JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY))
        .map_err(|_| AttachRefusal::Unreadable)?;
    Ok(out)
}

fn encode_png(image: &DynamicImage) -> Result<Vec<u8>, AttachRefusal> {
    let mut out = Vec::new();
    image
        .write_with_encoder(PngEncoder::new(&mut out))
        .map_err(|_| AttachRefusal::Unreadable)?;
    Ok(out)
}

fn format_of(media_type: ImageType) -> ImageFormat {
    match media_type {
        ImageType::Png => ImageFormat::Png,
        ImageType::Jpeg => ImageFormat::Jpeg,
        ImageType::Gif => ImageFormat::Gif,
        ImageType::Webp => ImageFormat::WebP,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use image::codecs::gif::{GifDecoder, GifEncoder};
    use image::codecs::jpeg::JpegEncoder;
    use image::codecs::png::PngEncoder;
    use image::{AnimationDecoder, DynamicImage, Frame, Rgb, RgbImage, Rgba, RgbaImage};

    use super::*;

    const WHITE: [u8; 3] = [255, 255, 255];
    const RED: [u8; 3] = [200, 30, 30];
    const EXIF_HEADER: &[u8] = b"Exif\0\0";

    fn jpeg(image: &DynamicImage) -> Vec<u8> {
        let mut out = Vec::new();
        image
            .write_with_encoder(JpegEncoder::new_with_quality(&mut out, 90))
            .unwrap();
        out
    }

    fn png(image: &DynamicImage) -> Vec<u8> {
        let mut out = Vec::new();
        image.write_with_encoder(PngEncoder::new(&mut out)).unwrap();
        out
    }

    /// A smooth gradient: it compresses badly, like a photo.
    fn photo(width: u32, height: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_fn(width, height, |x, y| {
            Rgb([(x * 255 / width) as u8, (y * 255 / height) as u8, 128])
        }))
    }

    /// Flat colours and a few rectangles: text and UI, as a screenshot is.
    fn screenshot(width: u32, height: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_fn(width, height, |x, y| {
            if (100..400).contains(&x) && (100..300).contains(&y) {
                Rgb(RED)
            } else if (500..1100).contains(&x) && (50..120).contains(&y) {
                Rgb([30, 90, 200])
            } else {
                Rgb([250, 250, 250])
            }
        }))
    }

    /// An APP1 segment holding one EXIF orientation tag, little-endian.
    fn orientation_app1(orientation: u16) -> Vec<u8> {
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II*\0");
        tiff.extend_from_slice(&8u32.to_le_bytes());
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x0112u16.to_le_bytes());
        tiff.extend_from_slice(&3u16.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&orientation.to_le_bytes());
        tiff.extend_from_slice(&[0, 0]);
        tiff.extend_from_slice(&0u32.to_le_bytes());
        let mut payload = EXIF_HEADER.to_vec();
        payload.extend_from_slice(&tiff);
        let length = (payload.len() + 2) as u16;
        let mut segment = vec![0xFF, 0xE1];
        segment.extend_from_slice(&length.to_be_bytes());
        segment.extend_from_slice(&payload);
        segment
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack
            .windows(needle.len())
            .any(|window| window == needle)
    }

    fn near(got: [u8; 3], want: [u8; 3]) -> bool {
        got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 8)
    }

    #[test]
    fn big_photo_is_shrunk_to_the_long_side_and_stays_a_jpeg() {
        let input = jpeg(&photo(2400, 1800));
        let out = prepare(&input).unwrap();
        assert_eq!(out.media_type, ImageType::Jpeg);
        assert_eq!(out.width, MAX_SIDE);
        assert!(out.height.abs_diff(1176) <= 1, "height {}", out.height);
        assert_eq!(ImageType::sniff(&out.bytes), Some(ImageType::Jpeg));
        assert!(out.size <= ATTACHMENT_MAX_BYTES);
        assert_eq!(out.size, out.bytes.len() as u64);
        assert_eq!(out.sha256, ContentHash::of(&out.bytes));
    }

    #[test]
    fn flat_png_stays_png_and_is_not_larger() {
        let input = png(&screenshot(1200, 800));
        let out = prepare(&input).unwrap();
        assert_eq!(out.media_type, ImageType::Png);
        assert_eq!((out.width, out.height), (1200, 800));
        assert_eq!(ImageType::sniff(&out.bytes), Some(ImageType::Png));
        assert!(out.bytes.len() <= input.len());
    }

    #[test]
    fn jpeg_orientation_is_applied_and_exif_is_dropped() {
        let plain = jpeg(&photo(200, 100));
        let mut input = plain[..2].to_vec();
        input.extend(orientation_app1(6));
        input.extend_from_slice(&plain[2..]);
        assert!(contains(&input, EXIF_HEADER), "the input carries EXIF");

        let out = prepare(&input).unwrap();
        assert_eq!((out.width, out.height), (100, 200));
        assert!(!contains(&out.bytes, EXIF_HEADER));
    }

    #[test]
    fn webp_alpha_is_flattened_onto_white() {
        let image = RgbaImage::from_fn(64, 64, |x, _| {
            if x < 32 {
                Rgba([0, 0, 0, 0])
            } else {
                Rgba([RED[0], RED[1], RED[2], 255])
            }
        });
        let mut webp = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(image)
            .write_to(&mut webp, ImageFormat::WebP)
            .unwrap();
        let input = webp.into_inner();

        let out = prepare(&input).unwrap();
        assert_eq!(out.media_type, ImageType::Jpeg);
        let decoded = image::load_from_memory(&out.bytes).unwrap().to_rgb8();
        let clear = decoded.get_pixel(10, 10).0;
        assert!(near(clear, WHITE), "transparent pixel came out {clear:?}");
        let solid = decoded.get_pixel(50, 32).0;
        assert!(near(solid, RED), "opaque pixel came out {solid:?}");
    }

    #[test]
    fn animated_gif_passes_through_unchanged() {
        let frames = vec![
            Frame::new(RgbaImage::from_pixel(40, 30, Rgba([255, 0, 0, 255]))),
            Frame::new(RgbaImage::from_pixel(40, 30, Rgba([0, 0, 255, 255]))),
        ];
        let mut input = Vec::new();
        GifEncoder::new(&mut input).encode_frames(frames).unwrap();

        let frame_count = GifDecoder::new(Cursor::new(input.as_slice()))
            .unwrap()
            .into_frames()
            .count();
        assert_eq!(frame_count, 2, "the input is animated");

        let out = prepare(&input).unwrap();
        assert_eq!(out.bytes, input);
        assert_eq!(out.media_type, ImageType::Gif);
        assert_eq!((out.width, out.height), (40, 30));
    }

    #[test]
    fn oversized_gif_is_too_large() {
        let mut input = b"GIF89a".to_vec();
        input.resize(6 + ATTACHMENT_MAX_BYTES as usize, 0);
        let len = input.len() as u64;
        assert_eq!(
            prepare(&input).unwrap_err(),
            AttachRefusal::TooLarge { bytes: len }
        );
    }

    #[test]
    fn noise_png_still_over_the_cap_is_too_large() {
        let mut seed = 1u32;
        let raw: Vec<u8> = (0..MAX_SIDE * MAX_SIDE * 4)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            })
            .collect();
        let noise = RgbaImage::from_raw(MAX_SIDE, MAX_SIDE, raw).unwrap();
        let input = png(&DynamicImage::ImageRgba8(noise));
        match prepare(&input) {
            Err(AttachRefusal::TooLarge { bytes }) => {
                assert!(bytes > ATTACHMENT_MAX_BYTES, "{bytes}");
            }
            other => panic!("expected TooLarge, got {other:?}"),
        }
    }

    #[test]
    fn a_pdf_is_not_an_image() {
        let input = b"%PDF-1.4 \n1 0 obj << /Type /Catalog >> endobj\n";
        assert_eq!(prepare(input).unwrap_err(), AttachRefusal::NotAnImage);
    }

    #[test]
    fn a_truncated_png_is_unreadable() {
        let input = png(&photo(16, 16));
        assert!(input.len() > 40);
        assert_eq!(
            prepare(&input[..40]).unwrap_err(),
            AttachRefusal::Unreadable
        );
    }

    #[test]
    fn store_writes_the_bytes_once_under_their_hash() {
        let dir = tempfile::tempdir().unwrap();
        let prepared = prepare(&png(&photo(8, 8))).unwrap();

        let path = store(dir.path(), &prepared).unwrap();
        assert_eq!(
            path,
            dir.path()
                .join("attachments")
                .join(prepared.sha256.to_hex())
        );
        assert_eq!(fs::read(&path).unwrap(), prepared.bytes);

        // A second store leaves the file alone: a rewrite would show here.
        fs::write(&path, b"kept").unwrap();
        assert_eq!(store(dir.path(), &prepared).unwrap(), path);
        assert_eq!(fs::read(&path).unwrap(), b"kept");

        // Only the stored file is there: no temporary file was left behind.
        let entries = fs::read_dir(attachment_dir(dir.path())).unwrap().count();
        assert_eq!(entries, 1);
    }

    #[test]
    fn a_file_is_attached_as_the_image_it_is_or_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        // The bytes say what it is, not the name.
        let picture = dir.path().join("photo.dat");
        let bytes = png(&photo(8, 8));
        fs::write(&picture, &bytes).unwrap();
        let prepared = prepare(&bytes).unwrap();
        assert_eq!(
            attach(dir.path(), AttachSource::File(picture)).unwrap(),
            Attached::Image(prepared.attached())
        );
        assert!(attachment_path(dir.path(), prepared.sha256).is_file());

        let content = b"%PDF-1.4 not a picture";
        let notes = dir.path().join("notes.pdf");
        fs::write(&notes, content).unwrap();
        let sha256 = ContentHash::of(content);
        assert_eq!(
            attach(dir.path(), AttachSource::File(notes)).unwrap(),
            Attached::File(AttachedFile {
                sha256,
                name: "notes.pdf".into(),
                size: content.len() as u64,
                replace: None,
            })
        );
        assert_eq!(
            fs::read(attachment_path(dir.path(), sha256)).unwrap(),
            content
        );
    }

    #[test]
    fn pasted_bytes_are_an_image_or_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = png(&photo(8, 8));
        let prepared = prepare(&bytes).unwrap();
        assert_eq!(
            attach(dir.path(), AttachSource::Bytes(bytes)).unwrap(),
            Attached::Image(prepared.attached())
        );
        let refused = attach(dir.path(), AttachSource::Bytes(b"%PDF-1.4".to_vec()));
        assert_eq!(refused.unwrap_err().to_string(), "not an image");
        let stored = fs::read_dir(attachment_dir(dir.path())).unwrap().count();
        assert_eq!(stored, 1, "only the image");
    }

    #[test]
    fn attach_source_prints_the_size_of_its_bytes_not_the_bytes() {
        let printed = format!("{:?}", AttachSource::Bytes(vec![7; 1_000_000]));
        assert_eq!(printed, "Bytes(1000000 bytes)");
    }

    #[test]
    fn store_file_copies_and_names_by_hash() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("notes.txt");
        let content = b"not an image, so it is copied as it is";
        fs::write(&source, content).unwrap();

        let (hash, size) = store_attachment_file(dir.path(), &source).unwrap();
        assert_eq!(hash, ContentHash::of(content));
        assert_eq!(size, content.len() as u64);
        assert_eq!(
            fs::read(attachment_path(dir.path(), hash)).unwrap(),
            content
        );

        // The same content again: the same file, and no temporary file left.
        assert_eq!(
            store_attachment_file(dir.path(), &source).unwrap(),
            (hash, size)
        );
        let names: Vec<String> = fs::read_dir(attachment_dir(dir.path()))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, [hash.to_hex()]);
    }
}
