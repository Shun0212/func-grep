//! Golden tests: run every case in tests/golden/ on the files in tests/corpus/ and compare
//! exit code and stdout byte for byte.
//!
//! Each golden file is:
//!     args: ["--color", "never", "retry"]
//!     exit: 0
//!     ---
//!     <expected stdout>
//!
//! After an intended output change, regenerate them with
//!     FUNC_GREP_BLESS=1 cargo test --test golden
//! and review the diff.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dest = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &dest);
        } else {
            fs::copy(entry.path(), dest).unwrap();
        }
    }
}

struct Case {
    path: PathBuf,
    args: Vec<String>,
    exit: i32,
    stdout: Vec<u8>,
}

fn parse(path: PathBuf) -> Case {
    let data = fs::read(&path).unwrap();
    let sep = b"\n---\n";
    let at = data.windows(sep.len()).position(|w| w == sep).expect("missing --- line");
    let header = std::str::from_utf8(&data[..at]).unwrap();
    let mut args = None;
    let mut exit = None;
    for line in header.lines() {
        if let Some(a) = line.strip_prefix("args: ") {
            args = Some(serde_json::from_str(a).unwrap());
        } else if let Some(e) = line.strip_prefix("exit: ") {
            exit = Some(e.parse().unwrap());
        }
    }
    Case {
        path,
        args: args.expect("missing args"),
        exit: exit.expect("missing exit"),
        stdout: data[at + sep.len()..].to_vec(),
    }
}

#[test]
fn golden() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    // Run outside any git repository, so .gitignore handling does not depend on where
    // the source tree lives; the corpus includes node_modules/ and a hidden directory.
    let work = tempfile::tempdir().unwrap();
    copy_dir(&root.join("corpus"), work.path());

    let bless = std::env::var_os("FUNC_GREP_BLESS").is_some();
    let mut paths: Vec<PathBuf> = fs::read_dir(root.join("golden"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "txt"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no golden files");

    let mut failures = Vec::new();
    for path in paths {
        let case = parse(path);
        let out = Command::new(env!("CARGO_BIN_EXE_func-grep"))
            .args(&case.args)
            .current_dir(work.path())
            .output()
            .unwrap();
        let exit = out.status.code().unwrap();
        if bless {
            let header = format!(
                "args: {}\nexit: {exit}\n---\n",
                serde_json::to_string(&case.args).unwrap().replace("\",\"", "\", \"")
            );
            let mut data = header.into_bytes();
            data.extend_from_slice(&out.stdout);
            fs::write(&case.path, data).unwrap();
        } else if exit != case.exit || out.stdout != case.stdout {
            failures.push(format!(
                "{}: {:?}\n  exit {exit} (want {})\n--- got ---\n{}\n--- want ---\n{}",
                case.path.file_name().unwrap().to_string_lossy(),
                case.args,
                case.exit,
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&case.stdout),
            ));
        }
    }
    assert!(failures.is_empty(), "{} golden case(s) differ:\n\n{}", failures.len(), failures.join("\n\n"));
}
