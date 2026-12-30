//! The watched screen as the tool holds it: the PC's whole pictures and changed places laid into one.

use std::io::Cursor;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::{ImageFormat, RgbImage};
use serde::Deserialize;

use crate::changed::Rect;

const QUALITY: u8 = 80;
/// The width of the whole screen shown small.
const SMALL_WIDTH: u32 = 480;

/// A changed place as it now looks.
#[derive(Debug, Deserialize)]
pub struct Patch {
  /// Left, top, width and height in the picture's pixels.
  pub rect: [u32; 4],
  pub after: String,
}

/// `picture` as a JPEG in base64.
pub fn encoded(picture: &RgbImage) -> Option<String> {
  let mut bytes = Vec::new();

  JpegEncoder::new_with_quality(&mut bytes, QUALITY).encode_image(picture).ok()?;

  Some(STANDARD.encode(bytes))
}

/// The part of `picture` between `left`, `top`, `right` and `bottom`, as a JPEG in base64.
pub fn part(picture: &RgbImage, [left, top, right, bottom]: Rect) -> Option<String> {
  encoded(&imageops::crop_imm(picture, left, top, right - left, bottom - top).to_image())
}

/// The whole of `picture` made small, as a JPEG in base64; a picture as narrow already stays as it is.
pub fn small(picture: &RgbImage) -> Option<String> {
  let (width, height) = picture.dimensions();

  if width <= SMALL_WIDTH {
    return encoded(picture);
  }

  let height = (height * SMALL_WIDTH / width).max(1);

  encoded(&imageops::resize(picture, SMALL_WIDTH, height, FilterType::Lanczos3))
}

#[derive(Default)]
pub struct Canvas {
  picture: Option<RgbImage>,
}

fn decoded(encoded: &str) -> Result<RgbImage, String> {
  let bytes = STANDARD.decode(encoded).map_err(|why| format!("a picture does not read: {why}"))?;

  image::load(Cursor::new(bytes), ImageFormat::Jpeg)
    .map(|picture| picture.into_rgb8())
    .map_err(|why| format!("a picture does not read: {why}"))
}

impl Canvas {
  /// Lays one picture the PC sent over what is held: the `whole` of `size`, or the changes to it.
  pub fn lay(&mut self, size: [u32; 2], whole: Option<&str>, changes: &[Patch]) -> Result<(), String> {
    if let Some(whole) = whole {
      self.picture = Some(decoded(whole)?);
    }

    let picture = self
      .picture
      .as_mut()
      .filter(|picture| <[u32; 2]>::from(picture.dimensions()) == size)
      .ok_or("the PC sent changes to a picture it has not sent")?;

    for patch in changes {
      let [x, y, ..] = patch.rect;

      imageops::replace(picture, &decoded(&patch.after)?, x.into(), y.into());
    }

    Ok(())
  }

  /// The screen as it is held, once a picture of it is.
  pub fn picture(&self) -> Option<&RgbImage> {
    self.picture.as_ref()
  }

  /// The screen's width and height, once a picture of it is held.
  pub fn size(&self) -> Option<[u32; 2]> {
    self.picture.as_ref().map(|picture| picture.dimensions().into())
  }

  /// The screen as a JPEG in base64.
  pub fn jpeg(&self) -> Option<String> {
    encoded(self.picture.as_ref()?)
  }
}
