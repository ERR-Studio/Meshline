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
        // Windows 上没有能把「目录里新增或改名的那一条」刷到盘上的受支持操作：目录句柄开得出来
        // （FILE_FLAG_BACKUP_SEMANTICS 加写权限，`custom_flags` 是安全方法），FlushFileBuffers 也
        // 返回成功，但 MS-FSA 只在文件系统协议层承诺目录刷写持久化目录结构，Win32 侧没有对应保证，
        // 实测也不写那条新目录项。
        //
        // 丢的是**断电**这一档：进程崩溃不受影响（rename 早已返回），掉电之后刚刚 rename 的文件
        // 可能不在目录里。本模块只管本机的历史与状态文件，不对外签任何持久性声明；存储分片那边更
        // 严格，答不出就答假（`FileShardStore::survives_power_loss`）。
        let _ = dir;
        Ok(())
    }
}
