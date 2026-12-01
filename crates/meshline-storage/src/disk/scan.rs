// SPDX-License-Identifier: GPL-3.0-or-later
//! 目录遍历：启动时把盘上的分片数一遍，顺手清掉上次留下的临时文件。
//!
//! 这一步是配额「活过重启」的全部机关：账本不另存一份日记账，而是**从磁盘事实重建**。这样
//! 记账与真实占用不可能漂移——没有第二个地方可以记错。

use std::fs;
use std::io;
use std::path::Path;

use meshline_core::NodeId;

use super::layout::{self, TEMP_EXT};
use crate::store::ShardKey;

/// 遍历根目录下的每一个分片文件，给出所有者、键与文件长度。
///
/// 不认识的路径一律跳过：临时文件、别的程序留下的杂物都不会被当成一片分片，也就不会进入
/// 任何记账。返回结果按路径排序，重启后逐次扫描得到同一个顺序。
///
/// # Errors
///
/// 根目录走得进去但读不出来时返回错误——静默跳过读失败会把一次丢数据说成一次干净的启动。
pub(crate) fn walk(root: &Path) -> io::Result<Vec<(NodeId, ShardKey, u64)>> {
    let mut found = Vec::new();
    for_each_file(root, &mut |path| {
        if let Some((owner, key)) = layout::parse(path, root) {
            let len = fs::metadata(path)?.len();
            found.push((owner, key, len));
        }
        Ok(())
    })?;
    found.sort();
    Ok(found)
}

/// 清掉上一次运行留下的临时文件：它们从来不是分片，留着只会占地方。
///
/// # Errors
///
/// 目录读不出来时返回错误；删不掉的单个文件只是被跳过（它本来也不影响任何一次读）。
pub(crate) fn sweep_temps(root: &Path) -> io::Result<usize> {
    let mut removed = 0;
    for_each_file(root, &mut |path| {
        let is_temp = path
            .extension()
            .is_some_and(|extension| extension == TEMP_EXT);
        if is_temp && layout::remove(path).unwrap_or(false) {
            removed += 1;
        }
        Ok(())
    })?;
    Ok(removed)
}

/// 深度固定的三层遍历：所有者目录 / 对象目录 / 分片文件。
fn for_each_file(root: &Path, act: &mut impl FnMut(&Path) -> io::Result<()>) -> io::Result<()> {
    let owners = match fs::read_dir(root) {
        Ok(owners) => owners,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for owner in owners {
        let owner = owner?;
        if !owner.file_type()?.is_dir() {
            continue;
        }
        for blob in fs::read_dir(owner.path())? {
            let blob = blob?;
            if !blob.file_type()?.is_dir() {
                continue;
            }
            for file in fs::read_dir(blob.path())? {
                let file = file?;
                if file.file_type()?.is_file() {
                    act(&file.path())?;
                }
            }
        }
    }
    Ok(())
}
