//! Runs jobs that find more jobs, such as folders that contain folders.

use std::sync::{Condvar, Mutex};
use std::thread;

/// More threads than this only compete for the disk.
const MAX_THREADS: usize = 8;

struct Queue<T> {
    jobs: Vec<T>,
    running: usize,
}

/// Returns once `work` has handled every job, including those it added.
pub fn each<T: Send>(jobs: Vec<T>, work: impl Fn(T, &mut Vec<T>) + Sync) {
    let queue = Mutex::new(Queue { jobs, running: 0 });
    let changed = Condvar::new();
    let worker = || {
        let mut found = Vec::new();
        loop {
            let mut q = queue.lock().unwrap();
            let job = loop {
                if let Some(job) = q.jobs.pop() {
                    break job;
                }
                if q.running == 0 {
                    return;
                }
                q = changed.wait(q).unwrap();
            };
            q.running += 1;
            drop(q);
            work(job, &mut found);
            let mut q = queue.lock().unwrap();
            q.running -= 1;
            q.jobs.append(&mut found);
            drop(q);
            changed.notify_all();
        }
    };
    let threads = thread::available_parallelism().map_or(1, |n| n.get());
    thread::scope(|scope| {
        for _ in 0..threads.min(MAX_THREADS) {
            scope.spawn(worker);
        }
    });
}
