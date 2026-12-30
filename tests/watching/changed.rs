//! Where a screen changed, as the watching finds it before the model is asked.

use std::time::{Duration, Instant};

use image::{Rgb, RgbImage};
use watching::changed::{Memory, between, parts};
use watching::drawn::{filled, screen, swayed, written};

#[test]
fn light_alone_changes_no_cell_and_a_letter_shows_where_it_stands() {
  let board = screen(3);
  let dim = swayed(board.clone(), 4);

  assert!(!between(&dim, &swayed(board.clone(), 13)).any());

  let mut lettered = swayed(board, 13);
  written(&mut lettered, [640, 600], "a", Rgb([20, 20, 20]));

  let marks = between(&dim, &lettered);
  let shown = parts(&marks).unwrap();

  assert!(marks.holds(646, 606) && !marks.holds(100, 100));
  assert_eq!(shown.len(), 1);
  assert!(
    shown[0][0] <= 640 && shown[0][2] >= 656 && shown[0][1] <= 600 && shown[0][3] >= 616,
    "{shown:?}"
  );
}

#[test]
fn a_caret_that_blinks_is_left_out_until_it_has_stood_for_ten_seconds() {
  let bare = screen(0);
  let mut caret = bare.clone();
  filled(&mut caret, [300, 62, 302, 80], Rgb([20, 20, 20]));

  let began = Instant::now();
  let at = |milliseconds: u64| began + Duration::from_millis(milliseconds);
  let mut memory = Memory::new(&bare);

  for step in 1..=6 {
    memory.see(if step % 2 == 1 { &caret } else { &bare }, at(step * 500));
  }

  assert!(memory.blinking(at(3_000)).holds(300, 70));
  assert!(!memory.moving(at(3_000)).any());
  assert!(!memory.blinking(at(13_000)).any());
}

#[test]
fn three_places_far_apart_are_shown_in_two_parts() {
  let before = RgbImage::from_pixel(1280, 720, Rgb([120; 3]));
  let mut after = before.clone();
  let places = [[64, 64], [320, 64], [1100, 600]];

  for [x, y] in places {
    filled(&mut after, [x, y, x + 16, y + 16], Rgb([250; 3]));
  }

  let shown = parts(&between(&before, &after)).unwrap();

  assert_eq!(shown.len(), 2, "{shown:?}");

  for [x, y] in places.map(|place| place.map(|side| side as u32)) {
    assert!(
      shown
        .iter()
        .any(|[left, top, right, bottom]| (*left..*right).contains(&x) && (*top..*bottom).contains(&y)),
      "{x} {y} {shown:?}"
    );
  }
}
