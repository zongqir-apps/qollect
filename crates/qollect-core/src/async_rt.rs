use std::future::Future;
use std::sync::OnceLock;
use tokio::runtime::Handle;
#[cfg(test)]
use tokio::runtime::{Builder, Runtime};
use tokio::task::JoinHandle;

static SHARED_HANDLE: OnceLock<Handle> = OnceLock::new();
#[cfg(test)]
static FALLBACK_RUNTIME: OnceLock<Runtime> = OnceLock::new();

/// Register an authoritative Tokio runtime handle during host startup (GPUI, CLI daemon, or headless test)
/// so dedicated OS listener threads (`WM_CLIPBOARDUPDATE`, `NSPasteboard` poller) dispatch onto
/// the shared runtime without creating duplicate thread pools.
pub fn init_runtime_handle(handle: Handle) {
    let _ = SHARED_HANDLE.set(handle);
}

/// Return the active or shared Tokio runtime handle.
/// Production code MUST register a handle via [`init_runtime_handle`] during host startup;
/// only `#[cfg(test)]` lazily initializes a single-threaded fallback runtime.
pub fn runtime_handle() -> Handle {
    if let Ok(handle) = Handle::try_current() {
        return handle;
    }
    if let Some(handle) = SHARED_HANDLE.get() {
        return handle.clone();
    }
    #[cfg(test)]
    {
        let rt = FALLBACK_RUNTIME.get_or_init(|| {
            eprintln!("[qollect-core] WARN: initializing test fallback Tokio runtime (worker_threads=1)");
            Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .thread_name("qollect-core-test-fallback-rt")
                .build()
                .expect("failed to build fallback qollect-core test tokio runtime")
        });
        rt.handle().clone()
    }
    #[cfg(not(test))]
    {
        panic!("qollect_core::async_rt::init_runtime_handle must be called before spawning outside Tokio");
    }
}

/// Safely spawn an async task from *any* thread (inside a Tokio context OR from a raw OS thread).
pub fn spawn<F>(future: F) -> JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    runtime_handle().spawn(future)
}

/// Run a Tokio future on the shared runtime and await its result without blocking foreign worker pools
/// (such as GPUI's `background_executor` or UI thread).
pub async fn run_on_tokio<F, T>(future: F) -> Result<T, String>
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let (tx, rx) = tokio::sync::oneshot::channel();
    spawn(async move {
        let out = future.await;
        let _ = tx.send(out);
    });
    rx.await.map_err(|_| "后台任务已中止".to_string())
}

/// Drive a Tokio-dependent future to completion from a foreign worker pool (e.g. startup/shutdown).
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

    #[test]
    fn run_on_tokio_resolves_cleanly_from_non_tokio_thread() {
        let out = std::thread::spawn(|| {
            let fut = run_on_tokio(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
                99
            });
            futures_like_block_on(fut)
        })
        .join()
        .expect("thread join");
        assert_eq!(out, Ok(99));
    }

    fn futures_like_block_on<F: Future>(fut: F) -> F::Output {
        use std::task::{Context, Poll, Wake, Waker};
        struct ThreadUnpark(std::thread::Thread);
        impl Wake for ThreadUnpark {
            fn wake(self: std::sync::Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = Waker::from(std::sync::Arc::new(ThreadUnpark(std::thread::current())));
        let mut cx = Context::from_waker(&waker);
        let mut fut = std::pin::pin!(fut);
        loop {
            match fut.as_mut().poll(&mut cx) {
                Poll::Ready(val) => return val,
                Poll::Pending => std::thread::park(),
            }
        }
    }
}
