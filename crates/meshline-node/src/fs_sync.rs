//! 目录项的落盘。
//!
//! 发布一个文件（同目录临时名 → fsync 文件 → rename）之后，还要让**目录项**也落盘：否则掉电之后
//! 文件的内容在、目录里却没有它的名字。

use std::io;
use std::path::Path;

/// 让 `dir` 的目录项落盘。
///
/// # Errors
///
/// Unix 上打开目录或 fsync 它失败时返回该错误。那是一次真的失败，调用方要据此知道「已经记下了」
/// 这句话还站不住。
pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::fs::File::open(dir)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        // Windows 没有等价的「目录 fsync」：打开目录句柄要 FILE_FLAG_BACKUP_SEMANTICS，那要 unsafe
        // 的 FFI（本仓库 forbid），而 FlushFileBuffers 对目录句柄也不承诺把目录项刷到盘上。
        //
        // 丢的是**断电**这一档的一致性：进程崩溃不受影响（rename 早已返回），但掉电之后刚刚
        // rename 的文件可能不在目录里。NTFS 自己记元数据日志，这一步只是少了那次显式确认。
        // 代价与「多一次 fsync」不是同一件事，所以写在这里而不是让它悄悄消失。
        let _ = dir;
        Ok(())
    }
}
