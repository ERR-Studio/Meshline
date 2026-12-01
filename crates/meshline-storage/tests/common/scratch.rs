// SPDX-License-Identifier: GPL-3.0-or-later
//! 集成测试里的「一块盘」：一个用完即删的临时目录。

#![allow(dead_code)]

/// 一个用完即删的临时目录（集成测试里的「一块盘」）。
pub struct Scratch {
    dir: std::path::PathBuf,
}

impl Scratch {
    /// 建一个空目录。
    pub fn new(tag: &str) -> Self {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let serial = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "meshline-scratch-{tag}-{}-{serial}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the scratch directory");
        Self { dir }
    }

    /// 目录本身。
    pub fn path(&self) -> &std::path::Path {
        &self.dir
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
