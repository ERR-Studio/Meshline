//! 两份输出路径的检查：它们是两个不同的文件，并且它们的父目录已经存在。

use std::fs;
use std::path::{Path, PathBuf};

use super::CeremonyError;

/// 两份输出是不是同一个文件：按「父目录的规范路径 + 文件名」比对，符号链接与 `./`、`../` 之类写法
/// 都落在同一个答案上。
///
/// 调用前父目录应当已经建好，否则规范路径拿不到，就只能按字面比——那种情况由 [`prepare_parents`]
/// 之后的第二次检查兜住。
pub(super) fn same_destination(public: &Path, secret: &Path) -> bool {
    key(public) == key(secret)
}

/// 建出两份输出的父目录，让 [`same_destination`] 能拿到规范路径。
pub(super) fn prepare_parents(public: &Path, secret: &Path) -> Result<(), CeremonyError> {
    for path in [public, secret] {
        let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        else {
            continue;
        };
        fs::create_dir_all(parent).map_err(|source| CeremonyError::Io {
            what: "the output directory",
            path: parent.display().to_string(),
            source,
        })?;
    }
    Ok(())
}

fn key(path: &Path) -> PathBuf {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
    parent.join(path.file_name().unwrap_or_default())
}
