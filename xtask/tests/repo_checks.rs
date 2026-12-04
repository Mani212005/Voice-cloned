//! Repository rules that used to live only in prose, enforced on every `cargo test`:
//!
//! - no private call audio, recordings or model files are tracked (the repository is public);
//! - every relative link in a tracked markdown file resolves, anchors included;
//! - every `cargo run -p X --example Y`, `cargo xtask <sub>` and `scripts/...` reference in a
//!   tracked markdown file names something that exists.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Audio files that are allowed in the tree: the placeholder tones the call answerer ships.
const AUDIO_ALLOWLIST: &[&str] = &[
    "src/voice_clone/hfp/assets/beep_placeholder.wav",
    "src/voice_clone/hfp/assets/intro_placeholder.wav",
];

const AUDIO_EXTENSIONS: &[&str] = &[
    "wav", "mp3", "flac", "ogg", "oga", "opus", "m4a", "aac", "aiff", "aif", "amr", "wma", "webm",
];

/// Model files and engine runtime are fetched by `cargo xtask fetch-models`, never committed.
const MODEL_EXTENSIONS: &[&str] = &["gguf", "onnx", "safetensors", "pt", "pth", "ckpt"];

/// Directories whose content is private by definition.
const PRIVATE_DIRS: &[&str] = &[
    "voiceclone-calls",
    "voiceclone-data",
    "models/files",
    "models/runtime",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

/// Tracked files (relative to the repository root). Uses git; outside a git checkout it walks
/// the tree and skips the build output and ignored directories.
fn tracked_files() -> Vec<String> {
    let root = root();
    let out = Command::new("git")
        .args(["ls-files", "-z"])
        .current_dir(&root)
        .output();
    if let Ok(out) = out
        && out.status.success()
    {
        return String::from_utf8(out.stdout)
            .unwrap()
            .split('\0')
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect();
    }
    let mut files = Vec::new();
    walk(&root, &root, &mut files);
    files
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let rel = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .to_string();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if matches!(
            name.as_str(),
            "target" | ".git" | ".venv" | "__pycache__" | ".pytest_cache" | ".ruff_cache"
        ) {
            continue;
        }
        if path.is_dir() {
            walk(root, &path, out);
        } else {
            out.push(rel);
        }
    }
}

fn markdown_files() -> Vec<String> {
    tracked_files()
        .into_iter()
        .filter(|p| p.ends_with(".md"))
        .collect()
}

fn extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

#[test]
fn no_private_audio_or_models_are_tracked() {
    let mut bad = Vec::new();
    for f in tracked_files() {
        let in_private_dir = PRIVATE_DIRS
            .iter()
            .any(|d| f == *d || f.starts_with(&format!("{d}/")) || f.contains(&format!("/{d}/")));
        let ext = extension(&f);
        let audio =
            AUDIO_EXTENSIONS.contains(&ext.as_str()) && !AUDIO_ALLOWLIST.contains(&f.as_str());
        let model = MODEL_EXTENSIONS.contains(&ext.as_str());
        if in_private_dir || audio || model {
            bad.push(f);
        }
    }
    assert!(
        bad.is_empty(),
        "private recordings, call data or model files must never be committed \
         (add real fixtures as synthetic audio generated in the test): {bad:#?}"
    );
}

#[test]
fn audio_allowlist_entries_exist() {
    for f in AUDIO_ALLOWLIST {
        assert!(root().join(f).is_file(), "stale audio allowlist entry {f}");
    }
}

/// The text of `md` with fenced code blocks blanked out (links inside code are not links).
fn prose_lines(text: &str) -> Vec<(usize, String)> {
    let mut fenced = false;
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if !fenced {
            out.push((i + 1, line.to_owned()));
        }
    }
    out
}

/// `(target)` of every inline markdown link `[text](target)` in `line`, skipping inline code.
fn link_targets(line: &str) -> Vec<String> {
    let mut targets = Vec::new();
    let mut in_code = false;
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'`' => in_code = !in_code,
            b']' if !in_code && bytes.get(i + 1) == Some(&b'(') => {
                if let Some(end) = line[i + 2..].find(')') {
                    targets.push(line[i + 2..i + 2 + end].to_owned());
                }
            }
            _ => {}
        }
        i += 1;
    }
    targets
}

/// GitHub's heading anchor: lowercase, drop everything but alphanumerics, spaces and hyphens,
/// spaces become hyphens.
fn slug(heading: &str) -> String {
    heading
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-')
        .map(|c| if c == ' ' { '-' } else { c })
        .collect()
}

fn anchors(text: &str) -> BTreeSet<String> {
    prose_lines(text)
        .into_iter()
        .filter_map(|(_, l)| {
            let t = l.trim_start();
            let hashes = t.chars().take_while(|c| *c == '#').count();
            (1..=6).contains(&hashes).then(|| slug(&t[hashes..]))
        })
        .collect()
}

#[test]
fn markdown_relative_links_resolve() {
    let root = root();
    let mut broken = Vec::new();
    for md in markdown_files() {
        let text = std::fs::read_to_string(root.join(&md)).unwrap();
        let dir = Path::new(&md).parent().unwrap().to_path_buf();
        for (line_no, line) in prose_lines(&text) {
            for target in link_targets(&line) {
                if target.contains("://") || target.starts_with("mailto:") {
                    continue;
                }
                let (path_part, anchor) = match target.split_once('#') {
                    Some((p, a)) => (p, Some(a)),
                    None => (target.as_str(), None),
                };
                let resolved = if path_part.is_empty() {
                    root.join(&md)
                } else {
                    normalize(&root.join(&dir).join(path_part))
                };
                if !resolved.exists() {
                    broken.push(format!("{md}:{line_no}: {target} (no such path)"));
                    continue;
                }
                if let Some(a) = anchor.filter(|a| !a.is_empty()) {
                    let Ok(body) = std::fs::read_to_string(&resolved) else {
                        continue;
                    };
                    if resolved.extension().is_some_and(|e| e == "md")
                        && !anchors(&body).contains(a)
                    {
                        broken.push(format!("{md}:{line_no}: {target} (no such heading)"));
                    }
                }
            }
        }
    }
    assert!(broken.is_empty(), "broken markdown links: {broken:#?}");
}

/// Resolve `.` and `..` without touching the filesystem.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// Package name to crate directory, from every `crates/*/Cargo.toml` and `xtask/Cargo.toml`.
fn packages() -> Vec<(String, PathBuf)> {
    let root = root();
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root.join("crates"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    dirs.push(root.join("xtask"));
    dirs.into_iter()
        .filter_map(|d| {
            let manifest = std::fs::read_to_string(d.join("Cargo.toml")).ok()?;
            let name = manifest
                .lines()
                .find_map(|l| l.strip_prefix("name = \""))?
                .split('"')
                .next()?
                .to_owned();
            Some((name, d))
        })
        .collect()
}

fn xtask_subcommands() -> BTreeSet<String> {
    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("--help")
        .output()
        .unwrap();
    let help = String::from_utf8(out.stdout).unwrap();
    help.lines()
        .skip_while(|l| !l.starts_with("Commands:"))
        .skip(1)
        .take_while(|l| l.starts_with("  "))
        .filter_map(|l| l.split_whitespace().next())
        .filter(|c| *c != "help")
        .map(str::to_owned)
        .collect()
}

/// Every line of `text` that is code: fenced blocks and inline `code` spans.
fn code_snippets(text: &str) -> Vec<(usize, String)> {
    let mut fenced = false;
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        } else if fenced {
            out.push((i + 1, line.to_owned()));
        } else {
            for (n, part) in line.split('`').enumerate() {
                if n % 2 == 1 {
                    out.push((i + 1, part.to_owned()));
                }
            }
        }
    }
    out
}

#[test]
fn markdown_commands_name_real_things() {
    let root = root();
    let packages = packages();
    let subcommands = xtask_subcommands();
    assert!(
        subcommands.contains("fetch-models"),
        "could not read the xtask subcommands: {subcommands:?}"
    );
    let mut bad = Vec::new();
    for md in markdown_files() {
        let text = std::fs::read_to_string(root.join(&md)).unwrap();
        for (line_no, snippet) in code_snippets(&text) {
            let words: Vec<&str> = snippet.split_whitespace().collect();
            let after = |flag: &str| {
                words
                    .iter()
                    .position(|w| *w == flag)
                    .and_then(|i| words.get(i + 1))
                    .copied()
            };
            if let Some(i) = words.iter().position(|w| *w == "xtask")
                && i > 0
                && words[i - 1] == "cargo"
                && let Some(sub) = words.get(i + 1)
                && !subcommands.contains(*sub)
            {
                bad.push(format!("{md}:{line_no}: cargo xtask {sub}"));
            }
            if let (Some(pkg), Some(example)) = (after("-p"), after("--example"))
                && words.contains(&"cargo")
                && words.contains(&"run")
            {
                let found = packages.iter().find(|(name, _)| name == pkg);
                if !found.is_some_and(|(_, dir)| {
                    dir.join("examples").join(format!("{example}.rs")).is_file()
                }) {
                    bad.push(format!("{md}:{line_no}: -p {pkg} --example {example}"));
                }
            }
            for w in &words {
                let w = w.trim_matches(|c| matches!(c, '\'' | '"' | ';' | ',' | '.'));
                if let Some(script) = w.strip_prefix("scripts/")
                    && !script.is_empty()
                    && !root.join("scripts").join(script).is_file()
                {
                    bad.push(format!("{md}:{line_no}: scripts/{script}"));
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "markdown names things that do not exist: {bad:#?}"
    );
}

/// Source comments point at docs and recipe files by path; those paths must exist.
#[test]
fn source_comments_reference_existing_files() {
    const PREFIXES: &[&str] = &[
        "docs/",
        "models/recipes/",
        "models/manifests/",
        "third_party/",
    ];
    let root = root();
    let mut missing = Vec::new();
    for f in tracked_files() {
        if !matches!(extension(&f).as_str(), "rs" | "toml" | "py" | "sh") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(root.join(&f)) else {
            continue;
        };
        for (i, line) in text.lines().enumerate() {
            for word in line.split(|c: char| {
                c.is_whitespace()
                    || matches!(c, '`' | '"' | '\'' | '(' | ')' | ',' | ';' | '[' | ']')
            }) {
                let word = word.trim_end_matches(['.', ':']);
                if PREFIXES.iter().any(|p| word.starts_with(p))
                    && word.len() > 2
                    && !word.contains(['*', '{', '<'])
                    && !root.join(word).exists()
                {
                    missing.push(format!("{f}:{}: {word}", i + 1));
                }
            }
        }
    }
    assert!(
        missing.is_empty(),
        "source files name paths that do not exist: {missing:#?}"
    );
}

#[test]
fn link_and_anchor_helpers_behave() {
    assert_eq!(
        link_targets("see [`a.md`](a.md#x-y) and `[not](link)` or [b](http://e.com)"),
        vec!["a.md#x-y", "http://e.com"]
    );
    assert_eq!(slug("macOS (Apple Silicon)"), "macos-apple-silicon");
    assert_eq!(slug("Engine settings and why"), "engine-settings-and-why");
    assert_eq!(
        normalize(Path::new("/a/b/../c/./d")),
        PathBuf::from("/a/c/d")
    );
}
