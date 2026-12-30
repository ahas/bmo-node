//! Screens drawn to measure the watching model on: a program's window that gains one thing with each change, the
//! light that sways over it and the scene that moves around it.

use std::sync::LazyLock;

use font8x8::UnicodeFonts;
use image::imageops::{self, FilterType};
use image::{GrayImage, Luma, Rgb, RgbImage};

pub const SIZE: [u32; 2] = [1280, 720];
/// The most changes a screen holds, each in a place of its own.
pub const CHANGES: usize = 20;

/// Left, top, right and bottom of the program's window.
const WINDOW: [i32; 4] = [80, 50, 1200, 680];
/// How far the scene around the window moves with each tick, and how far it goes before it begins again.
const PACE: u64 = 9;
const ROUND: u64 = 1_900;

/// Soft grey blots about 16 pixels wide, wide enough to be cut from anywhere in a round.
static SCENE: LazyLock<GrayImage> = LazyLock::new(|| {
  let grains = GrayImage::from_fn(200, 60, |x, y| {
    let mixed = (x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77)).wrapping_mul(0xC2B2_AE3D);

    Luma([mixed.to_be_bytes()[0]])
  });

  imageops::resize(&grains, 3_200, 960, FilterType::CatmullRom)
});

const COLUMNS: usize = 5;
const WORDS: [&str; 5] = ["Saved", "Error", "Ready", "Paused", "Done"];
const COLORS: [Rgb<u8>; 4] =
  [Rgb([200, 60, 60]), Rgb([50, 130, 70]), Rgb([60, 90, 190]), Rgb([190, 120, 30])];

pub fn filled(picture: &mut RgbImage, [left, top, right, bottom]: [i32; 4], color: Rgb<u8>) {
  for y in top.max(0)..bottom.min(picture.height() as i32) {
    for x in left.max(0)..right.min(picture.width() as i32) {
      picture.put_pixel(x as u32, y as u32, color);
    }
  }
}

/// `text` from `x`, `y`, its letters 16 pixels wide and high.
pub fn written(picture: &mut RgbImage, [x, y]: [i32; 2], text: &str, color: Rgb<u8>) {
  for (at, letter) in text.chars().enumerate() {
    let Some(glyph) = font8x8::BASIC_FONTS.get(letter) else {
      continue;
    };

    for (row, bits) in glyph.iter().enumerate() {
      for column in 0..8 {
        if bits & (1 << column) != 0 {
          let left = x + at as i32 * 16 + column * 2;
          let top = y + row as i32 * 2;

          filled(picture, [left, top, left + 2, top + 2], color);
        }
      }
    }
  }
}

/// The words on the box the change `number`, counted from 1, adds.
pub fn label(number: usize) -> String {
  format!("{} {number}", WORDS[(number - 1) % WORDS.len()])
}

/// The screen after `changes` changes: each adds a labelled box, coloured and lettered by its number.
pub fn screen(changes: usize) -> RgbImage {
  let mut picture = RgbImage::from_pixel(SIZE[0], SIZE[1], Rgb([40, 90, 150]));

  filled(&mut picture, WINDOW, Rgb([228, 228, 232]));
  written(&mut picture, [96, 62], "Status board", Rgb([20, 20, 20]));

  for number in 0..changes.min(CHANGES) {
    let [column, row] = [number % COLUMNS, number / COLUMNS].map(|part| part as i32);
    let [left, top] = [120 + column * 212, 120 + row * 132];
    filled(&mut picture, [left, top, left + 180, top + 100], COLORS[number % COLORS.len()]);
    written(&mut picture, [left + 16, top + 42], &label(number + 1), Rgb([255, 255, 255]));
  }

  picture
}

/// `picture` under a band of light that has moved on with each `tick`, so that no two ticks share a screen.
pub fn swayed(mut picture: RgbImage, tick: u32) -> RgbImage {
  for (x, y, pixel) in picture.enumerate_pixels_mut() {
    let phase = f64::from(x) / 180.0 + f64::from(y) / 260.0 + f64::from(tick) * 0.35;
    let light = 0.91 + 0.09 * phase.sin();

    *pixel = Rgb(pixel.0.map(|part| (f64::from(part) * light).round().min(255.0) as u8));
  }

  picture
}

/// `picture` with all around its window a scene that has moved on with each `tick`.
pub fn moving(mut picture: RgbImage, tick: u32) -> RgbImage {
  let shift = (u64::from(tick) * PACE % ROUND) as u32;
  let [left, top, right, bottom] = WINDOW.map(|side| side as u32);

  for (x, y, pixel) in picture.enumerate_pixels_mut() {
    if !((left..right).contains(&x) && (top..bottom).contains(&y)) {
      *pixel = Rgb([SCENE.get_pixel(x + shift, y)[0]; 3]);
    }
  }

  picture
}
