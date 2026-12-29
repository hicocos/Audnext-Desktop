//! A cancellable GET with a result owned by the serial reader queue.
//! The deadline bounds only the foreground wait. The network operation
//! (including a possible single-use cookie exchange) stays alive.
use super::*;
use std::time::Instant;
use tokio::{runtime::Handle, task::JoinHandle};

pub(super) struct Pending<T> {
    cancel: Arc<PageRequest>,
    task: Option<JoinHandle<Result<T>>>,
    rt: Handle,
}

impl<T: Send + 'static> Pending<T> {
    pub fn start<F>(rt: &Runtime, make: impl FnOnce(Arc<PageRequest>) -> F) -> Self
    where
        F: Future<Output = Result<T>> + Send + 'static,
    {
        let cancel = Arc::new(PageRequest::default());
        Self {
            task: Some(rt.spawn(make(cancel.clone()))),
            cancel,
            rt: rt.handle().clone(),
        }
    }

    pub fn ready(&self) -> bool {
        self.task.as_ref().is_none_or(JoinHandle::is_finished)
    }

    pub fn collect(slot: &mut Option<Self>, until: Option<Instant>) -> Option<Result<T>> {
        let job = slot.as_mut()?;
        let task = job.task.as_mut()?;
        let value = if let Some(deadline) = until
            && !task.is_finished()
        {
            if deadline <= Instant::now() {
                return None;
            }
            job.rt
                .block_on(async { tokio::time::timeout_at(deadline.into(), task).await })
                .ok()?
        } else {
            job.rt.block_on(task)
        };
        job.task = None;
        *slot = None;
        Some(value.unwrap_or(Err(INVALID_PAGE)))
    }
}

impl<T> Drop for Pending<T> {
    fn drop(&mut self) {
        // Owned and dropped on the reader thread, outside the runtime.
        // Drain rather than abort: logout must reclaim the same session.
        if let Some(task) = self.task.take() {
            self.cancel.cancel();
            let _ = self.rt.block_on(task);
        }
    }
}
