//! A machine's GPUs: the probe's `gpu` lines, in the columns `nvidia-smi` gives them in, and its report.

use serde::Serialize;

use super::js::parse_float;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gpu {
  pub index: f64,
  pub name: String,
  pub usage: Option<f64>,
  pub celsius: Option<f64>,
  pub mhz: Option<f64>,
  pub max_mhz: Option<f64>,
  pub memory_mhz: Option<f64>,
  pub watts: Option<f64>,
  pub watt_limit: Option<f64>,
  pub memory_used_mb: Option<f64>,
  pub memory_total_mb: Option<f64>,
  pub fan_percent: Option<f64>,
  /// The temperature the GPU slows itself down at, and whether thermal slowdown — the hardware's or the
  /// driver's — holds its clocks down now; none where the driver did not say.
  pub limit_celsius: Option<f64>,
  pub throttling: Option<bool>,
}

/// Whether one of the slowdown columns says it holds the clocks down; none where the driver did not say.
fn slowdown(cell: Option<&&str>) -> Option<bool> {
  match cell {
    Some(&"Active") => Some(true),
    Some(&"Not Active") => Some(false),
    _ => None,
  }
}

/// An element's first child of a name.
fn child<'a, 'input>(node: roxmltree::Node<'a, 'input>, name: &str) -> Option<roxmltree::Node<'a, 'input>> {
  node.children().find(|one| one.has_tag_name(name))
}

/// The temperature each GPU slows down at, in the order nvidia-smi lists them, out of its XML report;
/// none where there is no report or it does not say.
fn report_limits(lines: &[String]) -> Vec<Option<f64>> {
  if lines.is_empty() {
    return vec![];
  }

  let text = lines.join("\n");
  let options = roxmltree::ParsingOptions {
    allow_dtd: true,
    ..Default::default()
  };
  let Ok(report) = roxmltree::Document::parse_with_options(&text, options) else {
    return vec![];
  };
  let root = report.root_element();

  if !root.has_tag_name("nvidia_smi_log") {
    return vec![];
  }

  root
    .children()
    .filter(|one| one.has_tag_name("gpu"))
    .map(|gpu| {
      child(gpu, "temperature")
        .and_then(|temperature| child(temperature, "gpu_temp_slow_threshold"))
        .and_then(|threshold| threshold.text())
        .and_then(|text| parse_float(text.trim()))
    })
    .collect()
}

/// Each GPU's line, in the columns `nvidia-smi --query-gpu` gives them in, its slowdowns among them,
/// and the temperature it slows down at: a column of its own where NVML gave it, out of the report
/// otherwise.
pub fn read_gpus(lines: &[String], report: &[String]) -> Vec<Gpu> {
  let limits = report_limits(report);

  lines
    .iter()
    .filter_map(|line| {
      let cells: Vec<&str> = line.split(',').map(str::trim).collect();
      let at = |index: usize| cells.get(index).and_then(|cell| parse_float(cell));

      if cells.len() < 12 {
        return None;
      }

      let index = at(0)?;
      let hardware = slowdown(cells.get(12));
      let driver = slowdown(cells.get(13));
      let reported = (index >= 0.0 && index.fract() == 0.0)
        .then(|| limits.get(index as usize).copied().flatten())
        .flatten();

      Some(Gpu {
        index,
        name: cells[1].to_owned(),
        usage: at(2).map(|usage| usage / 100.0),
        celsius: at(3),
        mhz: at(4),
        max_mhz: at(5),
        memory_mhz: at(6),
        watts: at(7),
        watt_limit: at(8),
        memory_used_mb: at(9),
        memory_total_mb: at(10),
        fan_percent: at(11),
        limit_celsius: at(14).or(reported),
        throttling: (hardware.is_some() || driver.is_some())
          .then(|| hardware == Some(true) || driver == Some(true)),
      })
    })
    .collect()
}
