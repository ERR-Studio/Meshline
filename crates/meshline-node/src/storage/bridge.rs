// SPDX-License-Identifier: GPL-3.0-or-later
//! 同步接缝到 async 搬运之间的一根线。
//!
//! `meshline-message` 的内容存放接缝是同步的（`BlobPort::put` / `get`），而真实的分片搬运要等
//! 链路，只能是 async。把 async 塞进同步签名只有两种做法：阻塞调用方的运行时，或者把工作挪到
//! 一根自己的线程上。这里选后者——调用方阻塞在一根普通线程（或一个被让出的工作线程）上，运行时
//! 自己那条服务循环照常跑，回执才有机会被收下。
//!
//! **多线程运行时上还要把当前工作线程让出来**（[`tokio::task::block_in_place`]）：调用方常常就是
//! 某个 async 任务的线程，只把存储那段挪走、把调用的线程按住不动，服务循环仍可能排在同一根线程
//! 后面收不到回执。让出之后其它任务（含服务循环）会在别的线程上继续跑。
//!
//! 单线程运行时没有第二根线程可去，同步接缝在那里必然自锁——这样的调用方要走 async 入口
//! （[`super::StoragePlane::store_ciphertext`]），不是靠把服务循环调快。

use std::future::Future;
use std::sync::mpsc;
use std::time::Duration;

use crate::error::NodeError;

type Job = Box<dyn FnOnce(&tokio::runtime::Runtime) + Send>;

/// 一根只跑存储搬运的线程。
pub struct AsyncBridge {
    jobs: mpsc::Sender<Job>,
}

impl AsyncBridge {
    /// 起一根线程，线程上带一个自己的单线程运行时。
    ///
    /// # Errors
    ///
    /// 操作系统拒绝起线程时返回错误。
    pub fn new(name: &str) -> Result<Self, NodeError> {
        let (jobs, queue) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                for job in queue {
                    job(&runtime);
                }
            })
            .map_err(|error| NodeError::Io {
                what: "starting the storage worker thread",
                source: error,
            })?;
        Ok(Self { jobs })
    }

    /// 把一段 async 搬运交给那根线程，并在预算内等它的结果。
    ///
    /// # Errors
    ///
    /// 线程已经不在了，或预算内没有结果时返回错误。
    pub fn run<T, F>(
        &self,
        budget: Duration,
        future: F,
    ) -> Result<T, meshline_storage::StorageError>
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
    {
        // 多线程运行时上把当前工作线程让出来：调用方往往就是某个 async 任务的线程，按住它不放，
        // 服务循环可能排在同一根线程后面收不到回执。让出之后别的任务会在别的线程上继续跑。
        // 单线程运行时没有第二根线程可去，`block_in_place` 在那里会 panic，所以先看运行时的形状。
        if let Ok(handle) = tokio::runtime::Handle::try_current()
            && handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread
        {
            return tokio::task::block_in_place(|| self.dispatch(budget, future));
        }
        self.dispatch(budget, future)
    }

    fn dispatch<T, F>(
        &self,
        budget: Duration,
        future: F,
    ) -> Result<T, meshline_storage::StorageError>
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
    {
        let (answer, wait) = mpsc::channel();
        let job: Job = Box::new(move |runtime| {
            let value = runtime.block_on(future);
            let _ = answer.send(value);
        });
        self.jobs
            .send(job)
            .map_err(|_| meshline_storage::StorageError::Store {
                reason: "the storage worker thread has stopped",
            })?;
        wait.recv_timeout(budget)
            .map_err(|_| meshline_storage::StorageError::Store {
                reason: "the storage worker did not finish within its budget",
            })
    }
}
