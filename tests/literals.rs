//! The text of the repository holds no personal literal anywhere and no Hangul outside the words a person
//! reads: the language packs under `crates/server/lang/attached/`, whose sentences the service states in its
//! attachment, and the README and its translations at the root, the Korean one Korean and each naming it in
//! its language line.
//!
//! A personal literal is read off the machine the test runs on rather than written here, since a list of
//! them would itself be one: the account's name where its home is a person's, the machine's host name and
//! the e-mail address git commits under. A runner GitHub lends for one job is nobody's, so nothing is read
//! off it. The harness plugin's name, which bmo's conventions fix for every upstream unit, is the one name
//! exempt, read off the committed OpenAPI document's `x-harness`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// What is built, fetched or kept by tools rather than written: a folder, or `.git` as the file a worktree
/// holds in its place, which names where the repository's own folder stands.
const NOT_WRITTEN: &[&str] = &[".git", "target", "node_modules"];

fn written(name: &std::ffi::OsStr) -> bool {
  !NOT_WRITTEN.iter().any(|skip| name == *skip)
}

/// The folders of code, tests, units and documents, which hold no Hangul.
const ENGLISH: &[&str] = &["crates", "packages", "tests", "deploy", "docs"];

fn root() -> PathBuf {
  PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Every text file under `dir`, a file that is not UTF-8 passed over.
fn texts(dir: &Path, found: &mut Vec<(PathBuf, String)>) {
  let Ok(entries) = std::fs::read_dir(dir) else {
    return;
  };

  for entry in entries.flatten() {
    let path = entry.path();

    if !written(&entry.file_name()) {
      continue;
    }

    if path.is_dir() {
      texts(&path, found);
    } else if let Ok(text) = std::fs::read_to_string(&path) {
      found.push((path, text));
    }
  }
}

/// The files at the root, and those of the folders named.
fn files(folders: &[&str]) -> Vec<(PathBuf, String)> {
  let mut found = Vec::new();

  for entry in std::fs::read_dir(root()).expect("the root reads").flatten() {
    let path = entry.path();

    if path.is_file()
      && written(&entry.file_name())
      && let Ok(text) = std::fs::read_to_string(&path)
    {
      found.push((path, text));
    }
  }

  for folder in folders {
    texts(&root().join(folder), &mut found);
  }

  found
}

/// Whether `path` is the README or one of its translations at the root, `README.md` or `README.<lang>.md`.
fn is_readme(path: &Path) -> bool {
  let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
  path.parent() == Some(root().as_path()) && name.starts_with("README") && name.ends_with(".md")
}

/// The language packs of the sentences the attachment states.
fn is_language_pack(path: &Path) -> bool {
  path.starts_with(root().join("crates/server/lang/attached"))
}

fn hangul(one: char) -> bool {
  // The Hangul blocks by code point: jamo, compatibility jamo, extended jamo A and the syllables.
  matches!(u32::from(one), 0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F | 0xAC00..=0xD7FF)
}

fn shown(path: &Path, line: usize) -> String {
  format!("{}:{line}", path.strip_prefix(root()).unwrap_or(path).display())
}

/// The account's name, where its home stands under `/home`: a person's account rather than a service's.
fn account() -> Option<String> {
  // SAFETY: getpwuid reads the password database for this process's own user; the record it returns is
  // copied out before any other call could overwrite it.
  let record = unsafe { libc::getpwuid(libc::getuid()) };

  if record.is_null() {
    return None;
  }

  // SAFETY: a non-null record carries NUL-terminated name and home strings.
  let (name, home) = unsafe {
    (
      std::ffi::CStr::from_ptr((*record).pw_name).to_string_lossy().into_owned(),
      std::ffi::CStr::from_ptr((*record).pw_dir).to_string_lossy().into_owned(),
    )
  };

  Path::new(&home).starts_with("/home").then_some(name)
}

fn host() -> Option<String> {
  let name = std::fs::read_to_string("/proc/sys/kernel/hostname").ok()?.trim().to_owned();

  (name != "localhost").then_some(name)
}

fn committer() -> Option<String> {
  let output = Command::new("git")
    .args(["config", "user.email"])
    .current_dir(root())
    .stdin(Stdio::null())
    .output()
    .ok()?;
  let address = String::from_utf8_lossy(&output.stdout).trim().to_owned();

  (output.status.success() && !address.is_empty()).then_some(address)
}

/// The personal literals of this machine, each long enough to be told from a word by itself. None where
/// `runner_environment`, the value of `RUNNER_ENVIRONMENT`, says GitHub hosts it.
fn personal(runner_environment: Option<&str>) -> Vec<String> {
  if runner_environment == Some("github-hosted") {
    return Vec::new();
  }

  [account(), host(), committer()]
    .into_iter()
    .flatten()
    .map(|literal| literal.to_lowercase())
    .filter(|literal| literal.chars().count() >= 4)
    .collect()
}

/// The names the conventions fix that a personal literal may stand inside: the harness plugin's.
fn fixed_names() -> Vec<String> {
  let text = std::fs::read_to_string(root().join("docs/openapi.json")).expect("the document reads");
  let document: serde_json::Value = serde_json::from_str(&text).expect("the document is JSON");

  document["x-harness"]["plugin"].as_str().map(str::to_lowercase).into_iter().collect()
}

/// Whether `literal` stands in `line` as a word of its own, not inside a longer one.
fn holds(line: &str, literal: &str) -> bool {
  let line = line.to_lowercase();
  let word = |at: Option<char>| at.is_some_and(|one| one.is_alphanumeric() || one == '_');

  line.match_indices(literal).any(|(at, _)| {
    !word(line[..at].chars().next_back()) && !word(line[at + literal.len()..].chars().next())
  })
}

#[test]
fn no_code_test_or_document_but_the_readmes_holds_hangul() {
  let mut found = Vec::new();

  for (path, text) in files(ENGLISH)
    .into_iter()
    .filter(|(path, _)| !is_readme(path) && !is_language_pack(path))
  {
    for (index, line) in text.lines().enumerate() {
      if line.chars().any(hangul) {
        found.push(shown(&path, index + 1));
      }
    }
  }

  assert!(found.is_empty(), "Hangul: {found:#?}");
}

/// The license's copyright line, which names its holder by the owner's public handle, the one place a
/// personal literal is written on purpose.
fn holder_line(path: &Path, line: &str) -> bool {
  path == root().join("LICENSE") && line.starts_with("Copyright (c) ")
}

#[test]
fn no_file_holds_a_personal_literal() {
  let runner_environment = std::env::var("RUNNER_ENVIRONMENT").ok();
  let literals = personal(runner_environment.as_deref());
  let fixed = fixed_names();
  let mut found = Vec::new();

  for (path, text) in files(ENGLISH) {
    for (index, line) in text.lines().enumerate().filter(|(_, line)| !holder_line(&path, line)) {
      let line = fixed.iter().fold(line.to_lowercase(), |line, name| line.replace(name.as_str(), ""));

      for literal in &literals {
        if holds(&line, literal) {
          found.push(format!("{}: {literal}", shown(&path, index + 1)));
        }
      }
    }
  }

  assert!(found.is_empty(), "personal literals: {found:#?}");
}

#[test]
fn a_github_hosted_runner_alone_is_nobodys() {
  assert!(personal(Some("github-hosted")).is_empty());
  assert!(personal(Some("self-hosted")) == personal(None));
}
