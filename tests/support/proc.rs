//! A proc root of the test's own.

use std::path::Path;

/// Load, threads, memory, swap and pressure as the kernel words them.
pub fn fake_proc(
  dir: &Path,
  load1: f64,
  threads: usize,
  available_kb: u64,
  memory_full60: f64,
  swap_free_kb: u64,
) {
  std::fs::create_dir_all(dir.join("pressure")).unwrap();
  std::fs::write(dir.join("loadavg"), format!("{load1} 30.10 28.00 12/7136 80143\n")).unwrap();
  std::fs::write(
    dir.join("stat"),
    format!(
      "cpu  1 2 3 4\n{}intr 1\n",
      (0..threads).map(|cpu| format!("cpu{cpu} 1 2 3 4\n")).collect::<String>()
    ),
  )
  .unwrap();
  std::fs::write(
    dir.join("meminfo"),
    format!(
      "MemTotal:       33554432 kB\nMemFree:          200000 kB\nMemAvailable:   {available_kb} kB\nSwapTotal:      16777216 kB\nSwapFree:       {swap_free_kb} kB\n"
    ),
  )
  .unwrap();
  std::fs::write(
    dir.join("pressure/memory"),
    format!(
      "some avg10=30.00 avg60={} avg300=10.00 total=1\nfull avg10=28.00 avg60={memory_full60} avg300=9.00 total=1\n",
      memory_full60 + 3.0
    ),
  )
  .unwrap();
  std::fs::write(
    dir.join("pressure/cpu"),
    "some avg10=40.00 avg60=35.00 avg300=20.00 total=1\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=0\n",
  )
  .unwrap();
}
