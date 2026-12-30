//! Where a screen changed: cell by cell beyond the light on it, what blinks, what keeps moving, and the parts to
//! show the model.

use std::collections::{BTreeSet, VecDeque};
use std::ops::Range;
use std::time::{Duration, Instant};

use image::RgbImage;

/// The side of a cell in pixels; the cells at the right and bottom edge may be cut short.
const CELL: u32 = 16;

/// The bounds of the one gain a cell's brightness, and its colour, may differ by and be the same still.
const GAIN: (f32, f32) = (0.75, 1.34);
/// How far a pixel's brightness, and how many pixels, make a cell changed.
const LUMA_APART: f32 = 24.0;
const PIXELS_APART: usize = 4;
/// How far a cell's mean colour makes it changed.
const TINT_APART: f32 = 14.0;
/// How far a cell's mean brightness makes the light on it another.
const LEVEL_APART: f32 = 8.0;

/// How long a turn of a cell is remembered.
const REMEMBERED: Duration = Duration::from_secs(10);
/// How many returns to the look before make a cell blink, and how many turns make it move.
const RETURNS_BLINKING: usize = 3;
const TURNS_MOVING: usize = 4;

/// Changed cells this near each other are one part, which takes this many cells around them.
const NEAR: u32 = 4;
const MARGIN: u32 = 2;
/// The most parts shown; past a quarter of the screen they are no parts of it.
const PARTS_MOST: usize = 2;
const SHARE_MOST: u64 = 4;

/// Left, top, right and bottom in the picture's pixels.
pub type Rect = [u32; 4];

/// The cells of a screen, each marked or not.
#[derive(Clone, Debug)]
pub struct Cells {
  size: (u32, u32),
  marked: Vec<bool>,
}

fn columns(width: u32) -> u32 {
  width.div_ceil(CELL)
}

fn rect((width, height): (u32, u32), index: usize) -> Rect {
  let columns = columns(width);
  let index = index as u32;
  let (left, top) = (index % columns * CELL, index / columns * CELL);

  [left, top, (left + CELL).min(width), (top + CELL).min(height)]
}

impl Cells {
  fn by((width, height): (u32, u32), marked: impl FnMut(usize) -> bool) -> Self {
    let count = columns(width) * height.div_ceil(CELL);

    Self {
      size: (width, height),
      marked: (0..count as usize).map(marked).collect(),
    }
  }

  pub fn any(&self) -> bool {
    self.marked.contains(&true)
  }

  /// Whether the cell holding the pixel at `x`, `y` is marked.
  pub fn holds(&self, x: u32, y: u32) -> bool {
    self.marked[(y / CELL * columns(self.size.0) + x / CELL) as usize]
  }

  /// These cells but for those `other` marks too.
  pub fn without(&self, other: &Self) -> Self {
    Self::by(self.size, |index| {
      self.marked[index] && !other.marked.get(index).copied().unwrap_or(false)
    })
  }

  /// These cells but for those a part of `parts` shows.
  pub fn outside(&self, parts: &[Rect]) -> Self {
    Self::by(self.size, |index| {
      self.marked[index] && !parts.iter().any(|&part| overlap(part, rect(self.size, index)))
    })
  }

  fn rects(&self) -> impl Iterator<Item = Rect> {
    (0..self.marked.len())
      .filter(|index| self.marked[*index])
      .map(|index| rect(self.size, index))
  }
}

fn row(picture: &RgbImage, [left, _, right, _]: Rect, y: u32) -> &[u8] {
  let start = (y * picture.width() + left) as usize * 3;

  &picture.as_raw()[start..start + (right - left) as usize * 3]
}

fn rows([_, top, _, bottom]: Rect) -> Range<u32> {
  top..bottom
}

fn luma([red, green, blue]: [f32; 3]) -> f32 {
  0.299 * red + 0.587 * green + 0.114 * blue
}

fn pixels(picture: &RgbImage, cell: Rect) -> impl Iterator<Item = [f32; 3]> {
  rows(cell)
    .flat_map(move |y| row(picture, cell, y).as_chunks::<3>().0.iter().map(|pixel| pixel.map(f32::from)))
}

fn mean(picture: &RgbImage, cell: Rect) -> [f32; 3] {
  let (sum, count) = pixels(picture, cell).fold(([0.0; 3], 0.0), |(sum, count), pixel: [f32; 3]| {
    ([sum[0] + pixel[0], sum[1] + pixel[1], sum[2] + pixel[2]], count + 1.0)
  });

  sum.map(|part| part / count)
}

fn turned(before: &RgbImage, now: &RgbImage, cell: Rect) -> bool {
  if rows(cell).all(|y| row(before, cell, y) == row(now, cell, y)) {
    return false;
  }

  let lumas = || pixels(before, cell).map(luma).zip(pixels(now, cell).map(luma));
  let (both, alone) = lumas().fold((0.0, 0.0), |(both, alone), (a, b)| (both + a * b, alone + a * a));
  let gain = (both / f32::max(alone, 1.0)).clamp(GAIN.0, GAIN.1);

  if lumas().filter(|(a, b)| (b - a * gain).abs() > LUMA_APART).count() >= PIXELS_APART {
    return true;
  }

  let (was, is) = (mean(before, cell), mean(now, cell));
  let tint = (is.iter().sum::<f32>() / f32::max(was.iter().sum(), 1.0)).clamp(GAIN.0, GAIN.1);

  was.iter().zip(is).any(|(was, is)| (is - was * tint).abs() > TINT_APART)
}

/// The cells of `now` that changed from `before` in more than the light on them; all of them where the two differ
/// in size.
pub fn between(before: &RgbImage, now: &RgbImage) -> Cells {
  let size = now.dimensions();

  Cells::by(size, |index| before.dimensions() != size || turned(before, now, rect(size, index)))
}

/// Whether the mean brightness of any cell is another in `now`, a picture of `before`'s size.
pub fn lit(before: &RgbImage, now: &RgbImage) -> bool {
  let size = now.dimensions();

  Cells::by(size, |index| {
    let cell = rect(size, index);

    (luma(mean(now, cell)) - luma(mean(before, cell))).abs() >= LEVEL_APART
  })
  .any()
}

fn copied(picture: &mut RgbImage, from: &RgbImage, cell: Rect) {
  let width = picture.width();

  for y in rows(cell) {
    let start = (y * width + cell[0]) as usize * 3;
    let part = row(from, cell, y);
    let bytes: &mut [u8] = picture;

    bytes[start..start + part.len()].copy_from_slice(part);
  }
}

/// Lays the `cells` of `from` over `picture`, where the two are of one size.
pub fn cover(picture: &mut RgbImage, from: &RgbImage, cells: &Cells) {
  if picture.dimensions() == from.dimensions() && cells.size == from.dimensions() {
    for cell in cells.rects() {
      copied(picture, from, cell);
    }
  }
}

/// When each cell of a screen turned from one look to another, over the pictures it was seen in.
pub struct Memory {
  now: RgbImage,
  /// The look each cell had before the one it has.
  before: RgbImage,
  returns: Vec<VecDeque<Instant>>,
  turns: Vec<VecDeque<Instant>>,
}

fn kept(times: &mut VecDeque<Instant>, at: Instant, most: usize) {
  times.push_back(at);

  if times.len() > most {
    times.pop_front();
  }
}

impl Memory {
  pub fn new(picture: &RgbImage) -> Self {
    let count = Cells::by(picture.dimensions(), |_| false).marked.len();

    Self {
      now: picture.clone(),
      before: picture.clone(),
      returns: vec![VecDeque::new(); count],
      turns: vec![VecDeque::new(); count],
    }
  }

  /// The screen as it is `at` this moment. A screen of another size is remembered afresh.
  pub fn see(&mut self, picture: &RgbImage, at: Instant) {
    let size = picture.dimensions();

    if self.now.dimensions() != size {
      *self = Self::new(picture);
      return;
    }

    for index in 0..self.turns.len() {
      let cell = rect(size, index);

      if !turned(&self.now, picture, cell) {
        continue;
      }

      match turned(&self.before, picture, cell) {
        true => self.returns[index].clear(),
        false => kept(&mut self.returns[index], at, RETURNS_BLINKING),
      }

      kept(&mut self.turns[index], at, TURNS_MOVING);
      copied(&mut self.before, &self.now, cell);
    }

    self.now.clone_from(picture);
  }

  fn recent(times: &VecDeque<Instant>, most: usize, at: Instant) -> bool {
    times.len() == most
      && times.front().is_some_and(|first| at.saturating_duration_since(*first) < REMEMBERED)
  }

  /// The cells that go back and forth between two looks.
  pub fn blinking(&self, at: Instant) -> Cells {
    Cells::by(self.now.dimensions(), |index| Self::recent(&self.returns[index], RETURNS_BLINKING, at))
  }

  /// The cells that keep turning and do not blink.
  pub fn moving(&self, at: Instant) -> Cells {
    Cells::by(self.now.dimensions(), |index| Self::recent(&self.turns[index], TURNS_MOVING, at))
      .without(&self.blinking(at))
  }
}

fn area([left, top, right, bottom]: Rect) -> u64 {
  u64::from(right - left) * u64::from(bottom - top)
}

fn union(a: Rect, b: Rect) -> Rect {
  [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

fn overlap(a: Rect, b: Rect) -> bool {
  a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// The box around each group of marked cells that are near each other.
fn grouped(cells: &Cells) -> Vec<Rect> {
  let (width, height) = cells.size;
  let mut left: BTreeSet<(u32, u32)> = cells.rects().map(|[x, y, ..]| (x / CELL, y / CELL)).collect();
  let mut boxes = Vec::new();

  while let Some(first) = left.pop_first() {
    let mut group = vec![first];
    let mut at = 0;

    while let Some(&(x, y)) = group.get(at) {
      let near: Vec<_> = left
        .iter()
        .copied()
        .filter(|(other_x, other_y)| x.abs_diff(*other_x) <= NEAR && y.abs_diff(*other_y) <= NEAR)
        .collect();

      for cell in &near {
        left.remove(cell);
      }

      group.extend(near);
      at += 1;
    }

    let [min_x, min_y, max_x, max_y] = group
      .into_iter()
      .fold([first.0, first.1, first.0, first.1], |a, (x, y)| union(a, [x, y, x, y]));

    boxes.push([
      min_x.saturating_sub(MARGIN) * CELL,
      min_y.saturating_sub(MARGIN) * CELL,
      ((max_x + MARGIN + 1) * CELL).min(width),
      ((max_y + MARGIN + 1) * CELL).min(height),
    ]);
  }

  boxes
}

/// The two boxes to make one of: a pair that overlaps, else, past the most parts, the pair whose one box adds the
/// least.
fn to_join(boxes: &[Rect]) -> Option<(usize, usize)> {
  let pairs =
    || (0..boxes.len()).flat_map(|first| (first + 1..boxes.len()).map(move |second| (first, second)));

  pairs().find(|&(first, second)| overlap(boxes[first], boxes[second])).or_else(|| {
    pairs().filter(|_| boxes.len() > PARTS_MOST).min_by_key(|&(first, second)| {
      area(union(boxes[first], boxes[second])) - area(boxes[first]) - area(boxes[second])
    })
  })
}

/// The parts of the screen that show the marked cells, two at most; none where they would be so much of it that the
/// whole screen is to be shown.
pub fn parts(cells: &Cells) -> Option<Vec<Rect>> {
  let mut boxes = grouped(cells);

  while let Some((first, second)) = to_join(&boxes) {
    let other = boxes.remove(second);

    boxes[first] = union(boxes[first], other);
  }

  let (width, height) = cells.size;
  let shown: u64 = boxes.iter().map(|part| area(*part)).sum();

  (shown * SHARE_MOST <= u64::from(width) * u64::from(height)).then_some(boxes)
}
