use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};

use tsrs_core::context::Context;

// Background work recurses like request work (it may build programs and run checkers).
const WORKER_STACK_SIZE: usize = 512 << 20;
// Debounced tasks (snapshot updates, diagnostics refreshes) sleep on their worker, so keep a few spare.
const WORKER_COUNT: usize = 6;

type Task = Box<dyn FnOnce() + Send>;

// Queue manages background tasks execution
//
// Go starts a goroutine per task (`wg.Go`). Every OS thread owns a leak arena (docs/LSP.md "Threading
// model"), so tasks run on a fixed set of worker threads shared by all queues instead, started on first use;
// `Wait` waits for this queue's tasks like Go's WaitGroup (tasks enqueued by running tasks included).
pub struct Queue {
    pending: Arc<PendingCount>,
    closed: RwLock<bool>,
}

struct PendingCount {
    count: Mutex<usize>,
    zero: Condvar,
    // `when_done`. Not in Go.
    when_done: Mutex<Option<Task>>,
}

struct WorkerPool {
    tasks: Mutex<Tasks>,
    available: Condvar,
}

#[derive(Default)]
struct Tasks {
    queue: VecDeque<Task>,
    // How often `return_freed_memory` was called. Not in Go.
    memory_returns: usize,
}

#[expect(
    clippy::infinite_loop,
    reason = "background worker threads serve the process-wide queue until process exit"
)]
fn worker_pool() -> &'static WorkerPool {
    static POOL: OnceLock<&'static WorkerPool> = OnceLock::new();
    POOL.get_or_init(|| {
        let pool: &'static WorkerPool = Box::leak(Box::new(WorkerPool {
            tasks: Mutex::new(Tasks::default()),
            available: Condvar::new(),
        }));
        for i in 0..WORKER_COUNT {
            std::thread::Builder::new()
                .name(format!("project-background-{i}"))
                .stack_size(WORKER_STACK_SIZE)
                .spawn(move || {
                    let mut memory_returns = 0;
                    loop {
                        let task = {
                            let mut tasks = pool.tasks.lock().unwrap();
                            loop {
                                if let Some(task) = tasks.queue.pop_front() {
                                    break task;
                                }
                                if memory_returns != tasks.memory_returns {
                                    memory_returns = tasks.memory_returns;
                                    drop(tasks);
                                    tsrs_core::memsplit::heap_collect(true);
                                    tasks = pool.tasks.lock().unwrap();
                                    continue;
                                }
                                tasks = pool.available.wait(tasks).unwrap();
                            }
                        };
                        // Go: a panicking task crashes the process. Here the panic hook reports it and the shared
                        // worker keeps serving other queues.
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task));
                    }
                })
                .expect("failed to spawn background worker thread");
        }
        pool
    })
}

// Go `go f()` for work that is not tracked by a Queue (timer callbacks): runs `f` on the shared workers.
pub(crate) fn go(f: impl FnOnce() + Send + 'static) {
    let pool = worker_pool();
    pool.tasks.lock().unwrap().queue.push_back(Box::new(f));
    pool.available.notify_one();
}

/// Each worker returns its freed memory to the system (`heap_collect`) once it has no task.
pub(crate) fn return_freed_memory() {
    let pool = worker_pool();
    pool.tasks.lock().unwrap().memory_returns += 1;
    pool.available.notify_all();
}

// queue.go:16
// NewQueue creates a new background queue for managing background tasks execution.
pub fn new_queue() -> Queue {
    Queue {
        pending: Arc::new(PendingCount {
            count: Mutex::new(0),
            zero: Condvar::new(),
            when_done: Mutex::new(None),
        }),
        closed: RwLock::new(false),
    }
}

impl Queue {
    // queue.go:20
    pub fn enqueue(&self, ctx: &Context, f: impl FnOnce(&Context) + Send + 'static) {
        let closed = self.closed.read().unwrap();
        if *closed {
            return;
        }

        // Don't start new tasks if context is already cancelled
        if ctx.err().is_some() {
            return;
        }

        *self.pending.count.lock().unwrap() += 1;
        drop(closed);
        let pending = Arc::clone(&self.pending);
        let ctx = ctx.clone();
        let task: Task = Box::new(move || {
            let done = ScopeDone(pending);
            // Check context again before executing
            if ctx.err().is_some() {
                return;
            }
            f(&ctx);
            drop(done);
        });
        let pool = worker_pool();
        pool.tasks.lock().unwrap().queue.push_back(task);
        pool.available.notify_one();
    }

    // queue.go:44
    // Wait waits for all active tasks to complete.
    // It does not prevent new tasks from being enqueued while waiting.
    pub fn wait(&self) {
        // Waits for background workers, without holding a run slot (`tsrs_core::runslots`).
        tsrs_core::runslots::blocking(|| {
            let mut count = self.pending.count.lock().unwrap();
            while *count > 0 {
                count = self.pending.zero.wait(count).unwrap();
            }
        });
    }

    /// Runs `f` on a shared worker once no task is active; until then no thread waits. Replaces an earlier one that did
    /// not run yet. Not in Go.
    pub(crate) fn when_done(&self, f: impl FnOnce() + Send + 'static) {
        // Taken while the count is held, as in `ScopeDone`, so that the last task either sees `f` or ended before.
        let count = self.pending.count.lock().unwrap();
        if *count > 0 {
            *self.pending.when_done.lock().unwrap() = Some(Box::new(f));
        } else {
            drop(count);
            go(f);
        }
    }

    // queue.go:48
    pub fn close(&self) {
        *self.closed.write().unwrap() = true;
        self.wait();
    }
}

// Go's `defer wg.Done()` (also on panic).
struct ScopeDone(Arc<PendingCount>);

impl Drop for ScopeDone {
    fn drop(&mut self) {
        let mut count = self.0.count.lock().unwrap();
        *count -= 1;
        if *count == 0 {
            self.0.zero.notify_all();
            let when_done = self.0.when_done.lock().unwrap().take();
            drop(count);
            if let Some(f) = when_done {
                go(f);
            }
        }
    }
}
