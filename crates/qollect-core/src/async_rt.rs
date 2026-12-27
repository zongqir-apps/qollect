use std::future::Future;
use std::sync::OnceLock;
use tokio::runtime::{Builder, Handle, Runtime};
use tokio::task::JoinHandle;

static SHARED_HANDLE: OnceLock<Handle> = OnceLock::new();
static FALLBACK_RUNTIME: OnceLock<Runtime> = OnceLock::new();

/// Register an authoritative Tokio runtime handle during host startup (Tauri, GPUI, or CLI daemon)
/// so dedicated OS listener threads (`WM_CLIPBOARDUPDATE`, `NSPasteboard` poller) dispatch onto
/// the shared runtime without creating duplicate thread pools.
pub fn init_runtime_handle(handle: Handle) {
    let _ = SHARED_HANDLE.set(handle);
}

/// Return the active or shared Tokio runtime handle (initializing the fallback runtime if needed).
pub fn runtime_handle() -> Handle {
    if let Ok(handle) = Handle::try_current() {
        return handle;
    }
    if let Some(handle) = SHARED_HANDLE.get() {
        return handle.clone();
    }
    let rt = FALLBACK_RUNTIME.get_or_init(|| {
        Builder::new_multi_thread()
            .enable_all()
            .thread_name("qollect-core-rt")
            .build()
            .expect("failed to build fallback qollect-core tokio runtime")
    });
    rt.handle().clone()
}

/// Safely spawn an async task from *any* thread (inside a Tokio context OR from a raw OS thread).
pub fn spawn<F>(future: F) -> JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    runtime_handle().spawn(future)
}

/// Drive a Tokio-dependent future to completion from a foreign worker pool (e.g. GPUI's
/// `background_executor`) without waking non-Tokio local UI schedulers from Tokio worker threads.
pub fn block_on<F: Future>(future: F) -> F::Output {
    runtime_handle().block_on(future)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[tokio::test]
    async fn spawns_inside_active_tokio_context() {
        let out = spawn(async { 42 }).await.expect("task join");
        assert_eq!(out, 42);
    }

    #[test]
    fn spawns_safely_from_raw_os_thread_without_active_reactor() {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            spawn(async move {
                let _ = tx.send("ok");
            });
        })
        .join()
        .expect("os thread join");

        let val = rx
            .recv_timeout(Duration::from_secs(3))
            .expect("async task executed from raw OS thread");
        assert_eq!(val, "ok");
    }
}
