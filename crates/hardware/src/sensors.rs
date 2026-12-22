//! The kernel's own sensors: the probe's `hwmon` section read into temperatures with their limits and fans.

use std::sync::LazyLock;

use regex::Regex;

use super::js::{parse_float, round};
pub use bmo_node_client::hardware::{Fan, Sensor};

/// A board input nothing is wired to reads nought, -128 or a byte's top; such a figure is no
/// temperature.
pub fn plausible_celsius(celsius: f64) -> bool {
  celsius > 0.0 && celsius < 127.0
}

static CHIP_HEAD: LazyLock<Regex> =
  LazyLock::new(|| Regex::new(r"^chip (\S+) (\S*) ?(\S*)$").expect("the chip pattern"));
static CHIP_READING: LazyLock<Regex> = LazyLock::new(|| {
  Regex::new(r"^(.*)/(temp|fan)(\d+)_(input|label|crit|max):(.*)$").expect("the reading pattern")
});

#[derive(Default)]
struct Entry {
  input: Option<f64>,
  label: Option<String>,
  crit: Option<f64>,
  max: Option<f64>,
}

/// A limit hwmon gives in thousandths of a degree, as a temperature; a figure no part could run at is no
/// limit.
fn hwmon_limit(millidegrees: Option<f64>) -> Option<f64> {
  millidegrees
    .filter(|one| plausible_celsius(one / 1000.0))
    .map(|one| round(one / 100.0) / 10.0)
}

struct Chip {
  path: String,
  name: String,
  device: Option<String>,
  temps: Vec<(String, Entry)>,
  fans: Vec<(String, Entry)>,
}

fn entry<'a>(table: &'a mut Vec<(String, Entry)>, index: &str) -> &'a mut Entry {
  match table.iter().position(|(one, _)| one == index) {
    Some(at) => &mut table[at].1,
    None => {
      table.push((index.to_owned(), Entry::default()));
      &mut table.last_mut().expect("the entry just made").1
    }
  }
}

pub(crate) fn read_hwmon(lines: &[String]) -> (Vec<Sensor>, Vec<Fan>) {
  let mut chips: Vec<Chip> = Vec::new();

  for line in lines {
    if let Some(head) = CHIP_HEAD.captures(line.trim()) {
      let chip = Chip {
        path: head[1].to_owned(),
        name: Some(&head[2]).filter(|name| !name.is_empty()).unwrap_or("hwmon").to_owned(),
        device: Some(&head[3]).filter(|device| !device.is_empty()).map(|device| (*device).to_owned()),
        temps: vec![],
        fans: vec![],
      };

      match chips.iter().position(|one| one.path == chip.path) {
        Some(at) => chips[at] = chip,
        None => chips.push(chip),
      }

      continue;
    }

    let Some(reading) = CHIP_READING.captures(line) else {
      continue;
    };
    let Some(chip) = chips.iter_mut().find(|chip| chip.path == reading[1]) else {
      continue;
    };
    let table = if &reading[2] == "temp" { &mut chip.temps } else { &mut chip.fans };
    let one = entry(table, &reading[3]);

    match &reading[4] {
      "label" => one.label = Some(reading[5].trim().to_owned()),
      "crit" => one.crit = parse_float(&reading[5]),
      "max" => one.max = parse_float(&reading[5]),
      _ => one.input = parse_float(&reading[5]),
    }
  }

  let mut sensors = Vec::new();
  let mut fans = Vec::new();

  for chip in &chips {
    for (index, one) in &chip.temps {
      let Some(input) = one.input.filter(|input| plausible_celsius(input / 1000.0)) else {
        continue;
      };

      sensors.push(Sensor {
        chip: chip.name.clone(),
        device: chip.device.clone(),
        label: one.label.clone().unwrap_or_else(|| format!("temp{index}")),
        celsius: round(input / 100.0) / 10.0,
        limit_celsius: hwmon_limit(one.crit.or(one.max)),
      });
    }

    for (index, one) in &chip.fans {
      let Some(input) = one.input else {
        continue;
      };

      fans.push(Fan {
        chip: chip.name.clone(),
        label: one.label.clone().unwrap_or_else(|| format!("fan{index}")),
        rpm: input,
      });
    }
  }

  (sensors, fans)
}
