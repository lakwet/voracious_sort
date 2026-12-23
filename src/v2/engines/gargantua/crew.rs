//! The threads of one sort: the calling thread and helpers created once,
//! which run one job after another. A job is a list of tasks, one per thread
//! at most: thread i does task i first (what it left in its caches from the
//! job before serves again), then any task nobody has begun, and the job ends
//! when every task is done, not when every thread has come. A thread the
//! system starts late (Windows on a Snapdragon X: 5 threads of 12 started 5
//! to 11 ms after their creation, their cores asleep) then finds its work
//! done by the others, where a barrier would make them wait for it. The
//! calling thread alone can finish any job.

use std::any::Any;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, RwLock};
use std::thread::Thread;

/// Turns of a waiting thread's loop before it goes to sleep: about 20 to 50
/// us, longer than the steps the calling thread does alone between two jobs
/// (a few us), of the order of a wake-up by the system.
const SPINS: u32 = 1 << 10;

/// A job: `work` called once with each number below `tasks`.
#[derive(Clone, Copy)]
struct Job {
    work: *const (dyn Fn(usize) + Sync),
    tasks: usize,
}

// SAFETY: a shared reference to a `Sync` function, kept as a pointer; `Crew`
// says when it may be followed.
unsafe impl Send for Job {}
// SAFETY: as above.
unsafe impl Sync for Job {}

/// The threads of a sort (`with`).
pub(super) struct Crew {
    t: usize,
    /// The job's number (high half) and its tasks (low half).
    news: AtomicU64,
    job: RwLock<Option<Job>>,
    /// The number of the last job in which each task was taken. Every task of
    /// a job is taken before the next job, so a thread still at an old job
    /// takes none of the new one's.
    taken: Vec<AtomicU32>,
    /// The tasks of the job done so far.
    done: AtomicUsize,
    /// The first panic of a task of the job.
    panic: Mutex<Option<Box<dyn Any + Send>>>,
    over: AtomicBool,
    /// Where the helpers sleep between two jobs.
    bed: Mutex<()>,
    bell: Condvar,
    caller: Thread,
}

/// Sends the helpers home when dropped, also when the sort panics.
struct End<'c>(&'c Crew);

impl Drop for End<'_> {
    fn drop(&mut self) {
        self.0.over.store(true, Ordering::Release);
        self.0.wake();
    }
}

/// Runs `work` with a crew of `t` threads, the calling thread among them, the
/// others created for it.
pub(super) fn with<R>(t: usize, work: impl FnOnce(&Crew) -> R) -> R {
    let crew = Crew::new(t);
    std::thread::scope(|s| {
        let _end = End(&crew);
        for me in 1..crew.t {
            let crew = &crew;
            s.spawn(move || crew.helper(me));
        }
        work(&crew)
    })
}

/// As `with`, the others borrowed from the caller's rayon pool (the global
/// one outside of any): already running, they come at once if they are idle.
/// If they are busy, the calling thread does the work alone, then waits for
/// each to have seen that it is over.
#[cfg(any(test, feature = "voracious_multithread"))]
pub(super) fn with_pool<R>(t: usize, work: impl FnOnce(&Crew) -> R) -> R {
    let crew = Crew::new(t);
    rayon::in_place_scope(|s| {
        let _end = End(&crew);
        for me in 1..crew.t {
            let crew = &crew;
            s.spawn(move |_| crew.helper(me));
        }
        work(&crew)
    })
}

/// The threads of a sort whose caller names no number: one per core, and no more
/// than its rayon pool has with `pool` (a pool of 2 threads asks for a sort
/// on 2).
pub(super) fn default_threads(pool: bool) -> usize {
    let cores = crate::v2::cache::core_threads();
    if pool { cores.min(pool_threads()) } else { cores }
}

/// The threads of the caller's rayon pool (the global one outside of any).
#[cfg(any(test, feature = "voracious_multithread"))]
fn pool_threads() -> usize { rayon::current_num_threads() }

/// Without rayon: no limit.
#[cfg(not(any(test, feature = "voracious_multithread")))]
fn pool_threads() -> usize { usize::MAX }

/// Without rayon: `with`.
#[cfg(not(any(test, feature = "voracious_multithread")))]
pub(super) fn with_pool<R>(t: usize, work: impl FnOnce(&Crew) -> R) -> R { with(t, work) }

impl Crew {
    fn new(t: usize) -> Self {
        Self {
            t: t.max(1),
            news: AtomicU64::new(0),
            job: RwLock::new(None),
            taken: (0..t).map(|_| AtomicU32::new(0)).collect(),
            done: AtomicUsize::new(0),
            panic: Mutex::new(None),
            over: AtomicBool::new(false),
            bed: Mutex::new(()),
            bell: Condvar::new(),
            caller: std::thread::current(),
        }
    }

    /// The threads, the calling one among them.
    pub(super) fn threads(&self) -> usize { self.t }

    /// Calls `work` once with each number below `tasks` (the threads at
    /// most), on the threads that come; returns when every call has returned.
    /// A panic of `work` goes on here, once the other tasks are done. Called
    /// by the crew's calling thread, never from a task.
    pub(super) fn run(&self, tasks: usize, work: &(dyn Fn(usize) + Sync)) {
        assert!(tasks <= self.t, "gargantua: {} tasks for {} threads", tasks, self.t);
        if tasks <= 1 {
            return (0..tasks).for_each(work);
        }
        // SAFETY: only the lifetime changes. The pointer is followed by the
        // takers of this job's tasks alone (`help`), and this function
        // returns only once each of them is done with it.
        let work: *const (dyn Fn(usize) + Sync) = unsafe {
            std::mem::transmute::<&(dyn Fn(usize) + Sync), &'static (dyn Fn(usize) + Sync)>(work)
        };
        *self.job.write().expect("gargantua: lock") = Some(Job { work, tasks });
        self.done.store(0, Ordering::Relaxed);
        let number = (self.news.load(Ordering::Relaxed) >> 32) + 1;
        let news = number << 32 | tasks as u64;
        self.news.store(news, Ordering::Release);
        self.wake();
        self.help(news, 0);
        let mut spins = 0;
        while self.done.load(Ordering::Acquire) < tasks {
            if spins < SPINS {
                spins += 1;
                std::hint::spin_loop();
            } else {
                // Unparked by the task that ends the job.
                std::thread::park();
            }
        }
        // The lock released before the panic goes on, which would poison it.
        let panic = self.panic.lock().expect("gargantua: lock").take();
        if let Some(p) = panic {
            resume_unwind(p);
        }
    }

    /// Wakes the helpers asleep: the lock, taken after the news is written,
    /// waits for one that has just looked for news and is about to sleep.
    fn wake(&self) {
        drop(self.bed.lock().expect("gargantua: lock"));
        self.bell.notify_all();
    }

    /// The life of helper `me`: the jobs, until the crew is over.
    fn helper(&self, me: usize) {
        let mut last = 0;
        while let Some(news) = self.wait_news(last) {
            self.help(news, me);
            last = news;
        }
    }

    /// Waits for a job after `last`; `None` at the crew's end.
    fn wait_news(&self, last: u64) -> Option<u64> {
        let look = || {
            let news = self.news.load(Ordering::Acquire);
            let over = self.over.load(Ordering::Acquire);
            (over || news != last).then_some((!over).then_some(news))
        };
        for _ in 0..SPINS {
            if let Some(news) = look() {
                return news;
            }
            std::hint::spin_loop();
        }
        let mut bed = self.bed.lock().expect("gargantua: lock");
        loop {
            if let Some(news) = look() {
                return news;
            }
            bed = self.bell.wait(bed).expect("gargantua: lock");
        }
    }

    /// Thread `me` at the job `news`: its own task, then those not begun.
    fn help(&self, news: u64, me: usize) {
        let (number, tasks) = ((news >> 32) as u32, news as u32 as usize);
        for i in (0..tasks).map(|i| (me + i) % tasks).filter(|&i| self.take(number, i)) {
            let job = self.job.read().expect("gargantua: lock").expect("gargantua: a job");
            // SAFETY: task i of this job is taken and not done yet: `run` has
            // not returned, so the function is alive, and no other job was
            // written since.
            let work = unsafe { &*job.work };
            if let Err(p) = catch_unwind(AssertUnwindSafe(|| work(i))) {
                self.panic.lock().expect("gargantua: lock").get_or_insert(p);
            }
            if self.done.fetch_add(1, Ordering::AcqRel) + 1 == job.tasks {
                self.caller.unpark();
            }
        }
    }

    /// Takes task i of job `number`, unless it is taken (by that job, or by
    /// a later one).
    fn take(&self, number: u32, i: usize) -> bool {
        let last = self.taken[i].load(Ordering::Acquire);
        let order = (Ordering::AcqRel, Ordering::Relaxed);
        last < number && self.taken[i].compare_exchange(last, number, order.0, order.1).is_ok()
    }
}
