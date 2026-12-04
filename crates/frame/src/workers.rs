//! Bounded workers for frame preparation and diagnostic I/O.
//!
//! Loader workers remain separate: a long asset decode must not occupy the
//! frame executor. No schedule or ECS resource owns these pools.
use std::sync::OnceLock;

use rayon::{ThreadPool, ThreadPoolBuilder, prelude::*};

static COMPUTE: OnceLock<ThreadPool> = OnceLock::new();
static IO: OnceLock<ThreadPool> = OnceLock::new();

pub fn compute_pool() -> &'static ThreadPool {
    COMPUTE.get_or_init(|| {
        ThreadPoolBuilder::new()
            .num_threads(
                std::thread::available_parallelism()
                    .map_or(1, |n| n.get().saturating_sub(2).max(1)),
            )
            .thread_name(|index| format!("iw4l frame {index}"))
            .build()
            .expect("frame worker pool")
    })
}

/// Indexed input and output preserve submission order independently of
/// worker completion order.
pub fn compute_map<T: Send, R: Send>(jobs: Vec<T>, run: impl Fn(T) -> R + Send + Sync) -> Vec<R> {
    compute_pool().install(|| jobs.into_par_iter().map(run).collect())
}

pub fn compute_threads() -> Option<usize> {
    COMPUTE.get().map(ThreadPool::current_num_threads)
}

pub fn io_threads() -> Option<usize> {
    IO.get().map(ThreadPool::current_num_threads)
}

pub fn spawn_io(job: impl FnOnce() + Send + 'static) {
    IO.get_or_init(|| {
        ThreadPoolBuilder::new()
            .num_threads(1)
            .thread_name(|_| "iw4l io".into())
            .build()
            .expect("diagnostic I/O pool")
    })
    .spawn(job);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_map_and_nested_work() {
        let result = compute_map(vec![3, 1, 2], |n| compute_map(vec![n, n + 10], |v| v * 2));
        assert_eq!(result, vec![vec![6, 26], vec![2, 22], vec![4, 24]]);
    }
}
