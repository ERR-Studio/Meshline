// SPDX-License-Identifier: GPL-3.0-or-later
//! `src/` 下的每个文件都必须真的被编译进 crate。
//!
//! 一个没有被 `mod` 声明的 `.rs` 文件对 cargo 来说是隐形的：不编译、不 lint、测试不跑，`cargo check`
//! 与 CI 全绿。`plan.rs` 就这样在 `main` 上躺了两周——文件在，`pub mod plan;` 那行在某次重写
//! `lib.rs` 时掉了，于是 `DiscoveryPlan` 对装配层不存在。
//!
//! 这个检查是**文本的**：它读父模块文件里有没有 `mod <名字>;`。它挡不住 `#[path]` 这类冷门写法，
//! 但挡得住「文件在、模块声明没了」这一类，而那正是实际发生的事。

use std::fs;
use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("src is readable") {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

/// 一个源文件应当被声明的位置与名字。
fn declaration_for(file: &Path, src: &Path) -> (PathBuf, String) {
    let parent = file.parent().expect("a file has a parent directory");
    let name = if file.file_name().is_some_and(|name| name == "mod.rs") {
        // `foo/mod.rs` 是被 `foo` 这个名字声明的，声明写在它的上一层。
        let dir = parent;
        let declared_in = dir.parent().expect("a module directory has a parent");
        let parent_file = if declared_in == src {
            src.join("lib.rs")
        } else {
            declared_in.join("mod.rs")
        };
        let name = dir
            .file_name()
            .expect("a module directory has a name")
            .to_string_lossy()
            .into_owned();
        return (parent_file, name);
    } else {
        file.file_stem()
            .expect("a source file has a stem")
            .to_string_lossy()
            .into_owned()
    };
    let parent_file = if parent == src {
        src.join("lib.rs")
    } else {
        parent.join("mod.rs")
    };
    (parent_file, name)
}

fn declared_in(parent_file: &Path, name: &str) -> bool {
    let source = fs::read_to_string(parent_file)
        .unwrap_or_else(|error| panic!("{} is readable: {error}", parent_file.display()));
    source
        .lines()
        .any(|line| declaration_matches(line.trim(), name))
}

/// `mod wire;`、`pub mod wire;`、`pub(crate) mod wire;` 都算声明。
fn declaration_matches(line: &str, name: &str) -> bool {
    let line = line
        .strip_prefix("pub")
        .map(str::trim_start)
        .unwrap_or(line);
    let line = line
        .strip_prefix('(')
        .and_then(|rest| rest.split_once(')'))
        .map_or(line, |(_, tail)| tail.trim_start());
    line == format!("mod {name};")
}

#[test]
fn every_source_file_is_declared_somewhere() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let lib = src.join("lib.rs");
    let mut files = Vec::new();
    rust_files(&src, &mut files);

    let mut orphaned = Vec::new();
    for file in files {
        if file == lib {
            continue;
        }
        let (parent_file, name) = declaration_for(&file, &src);
        if !declared_in(&parent_file, &name) {
            orphaned.push(format!(
                "{} has no `mod {name};` in {}",
                file.display(),
                parent_file.display()
            ));
        }
    }
    assert!(
        orphaned.is_empty(),
        "these files would not be compiled:\n{}",
        orphaned.join("\n")
    );
}
