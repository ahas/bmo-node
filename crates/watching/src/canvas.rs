//! The watched screen as the tool holds it: the PC's whole pictures and changed places laid into one.

use std::io::Cursor;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::codecs::jpeg::JpegEncoder;
use image::{ImageFormat, RgbImage, imageops};
use serde::Deserialize;

const QUALITY: u8 = 80;

/// A changed place as it now looks.
#[derive(Debug, Deserialize)]
pub struct Patch {
  /// Left, top, width and height in the picture's pixels.
  pub rect: [u32; 4],
  pub after: String,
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

  /// The screen's width and height, once a picture of it is held.
  pub fn size(&self) -> Option<[u32; 2]> {
    self.picture.as_ref().map(|picture| picture.dimensions().into())
  }

  /// The screen as a JPEG in base64.
  pub fn jpeg(&self) -> Option<String> {
    let mut bytes = Vec::new();

    JpegEncoder::new_with_quality(&mut bytes, QUALITY)
      .encode_image(self.picture.as_ref()?)
      .ok()?;

    Some(STANDARD.encode(bytes))
  }
}
