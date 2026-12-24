//! The threads that share the work on one picture.
//!
//! rayon's own threads, one for each core, stay until the program ends, 1 MB
//! or more of stacks for a program that may show no picture again. These end
//! when they are let go.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rayon::{ThreadPool, ThreadPoolBuilder};

static POOL: Mutex<Option<Arc<ThreadPool>>> = Mutex::new(None);

fn pool() -> MutexGuard<'static, Option<Arc<ThreadPool>>> {
    POOL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `work` with rayon's parallel iterators on these threads, also those
/// of the libraries it calls.
pub(crate) fn run<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    // Within the threads already.
    if rayon::current_thread_index().is_some() {
        return work();
    }
    let shared = {
        let mut pool = pool();
        if pool.is_none() {
            *pool = ThreadPoolBuilder::new()
                .thread_name(|index| format!("image-{index}"))
                .build()
                .ok()
                .map(Arc::new);
        }
        pool.clone()
    };
    match shared {
        Some(shared) => shared.install(work),
        // rayon's own, if there are any.
        None => work(),
    }
}

/// Ends the threads, once the work on them is done. The next picture starts
/// new ones.
pub fn release() {
    // Dropped after the lock.
    let _pool = pool().take();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threads_let_go_end_and_come_back_for_the_next_picture() {
        let first = run(|| Arc::downgrade(pool().as_ref().expect("a pool")));
        assert!(run(|| rayon::current_thread_index().is_some()));
        release();
        // Other tests may still have work on them.
        for _ in 0..500 {
            if first.upgrade().is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(first.upgrade().is_none());
        assert_eq!(run(|| run(|| 7)), 7);
    }
}
