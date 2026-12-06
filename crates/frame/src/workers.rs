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

static PROCESS_CPUS: std::sync::OnceLock<Vec<usize>> = std::sync::OnceLock::new();

pub fn publish_process_cpus(cpus: Vec<usize>) {
    let _ = PROCESS_CPUS.set(cpus);
}

pub fn use_process_cpus() {
    if let Some(cpus) = PROCESS_CPUS.get() {
        set_thread_cpus(cpus);
    }
}

pub fn load_workers() -> usize {
    PROCESS_CPUS
        .get()
        .map(Vec::len)
        .or_else(|| std::thread::available_parallelism().ok().map(|n| n.get()))
        .map_or(1, |n| n.saturating_sub(2).max(1))
}

pub fn load_pool() -> &'static ThreadPool {
    static POOL: std::sync::OnceLock<ThreadPool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        ThreadPoolBuilder::new()
            .num_threads(load_workers())
            // Native parsers carry bounded capture tables on the stack.
            .stack_size(8 * 1024 * 1024)
            .thread_name(|index| format!("iw4l load {index}"))
            .start_handler(|_| use_process_cpus())
            .build()
            .expect("load worker pool")
    })
}

/// Schedule a future on the same bounded worker pool used for CPU-side load
/// work. A pending future gives its worker back rather than blocking it.
pub fn spawn_load<T: Send + 'static>(
    future: impl std::future::Future<Output = T> + Send + 'static,
) -> async_task::Task<T> {
    spawn_on(load_pool(), future)
}

fn spawn_on<T: Send + 'static>(
    pool: &'static ThreadPool,
    future: impl std::future::Future<Output = T> + Send + 'static,
) -> async_task::Task<T> {
    let tag = diag::current_alloc_tag();
    let (runnable, task) = async_task::Builder::new().propagate_panic(true).spawn(
        |_| future,
        move |runnable: async_task::Runnable| {
            pool.spawn_fifo(move || {
                let _guard = diag::alloc_scope(tag);
                runnable.run();
            });
        },
    );
    runnable.schedule();
    task
}

#[cfg(target_os = "linux")]
fn set_thread_cpus(cpus: &[usize]) {
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        for cpu in cpus {
            if *cpu >= libc::CPU_SETSIZE as usize {
                return;
            }
            libc::CPU_SET(*cpu, &mut set);
        }
        libc::sched_setaffinity(0, size_of::<libc::cpu_set_t>(), &raw const set);
    }
}

#[cfg(not(target_os = "linux"))]
fn set_thread_cpus(_cpus: &[usize]) {}
