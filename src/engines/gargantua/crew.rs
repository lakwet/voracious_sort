//! The threads of one sort: the calling thread and helpers, each created once,
//! by the first job with a task for it (keys in order are read by a few
//! threads, or one, before eight have started), which run one job after
//! another. A job is a list of tasks, one per thread
//! at most: thread i does task i first (what it left in its caches from the
//! job before serves again), then any task nobody has begun, and the job ends
//! when every task is done, not when every thread has come. A thread the
//! system starts late (Windows on a Snapdragon X: 5 threads of 12 started 5
//! to 11 ms after their creation, their cores asleep) then finds its work
//! done by the others, where a barrier would make them wait for it. The
//! calling thread alone can finish any job.

use std::any::Any;
use std::ops::Range;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, RwLock};
use std::thread::{Scope, Thread};

/// Turns of a waiting thread's loop before it goes to sleep: about 20 to 50
/// us, longer than the steps the calling thread does alone between two jobs
/// (a few us), of the order of a wake-up by the system.
const SPINS: u32 = 1 << 10;

/// How long a helper sleeps without a job before it leaves (`Desk::wait_news`), called again by the
/// next job that wants it (`Crew::call`). Not for speed: a helper taken by a thread that waits for a
/// job of its own (a part of a task that runs in parallel, as the key function of a sort by key may)
/// keeps that thread from going on, and the crew may be waiting for it. Long against the
/// steps that the calling thread does alone, a few ms at most.
const PATIENCE: std::time::Duration = std::time::Duration::from_millis(100);

/// Bytes read once, or written, for a second thread to be worth starting
/// (`Crew::light`): with k threads the calling one waits for a k-th of the time of
/// one, after k - 1 starts one by one, the least when k^2 is that time over the
/// one of a start, 15 to 40 us on Windows and Linux: 512 KiB at 10 to 30 GB/s.
const START_BYTES: usize = 1 << 19;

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
pub(crate) struct Crew<'s> {
    desk: &'s Desk,
    /// Starts the helpers of a range, called once with each.
    start: &'s (dyn Fn(Range<usize>) + Sync),
    /// The threads there, the calling one among them.
    started: AtomicUsize,
}

thread_local! {
    /// Whether this thread is in a task of a crew (`Task`).
    static IN_TASK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// This thread in a task of a crew, until dropped (by a panic too). A task may use the rayon
/// pool its crew comes from (the key function of a sort by key is the caller's): while it waits
/// for a job of its own, its thread takes any job of the pool, among them a helper of this
/// crew that has not started. That one leaves at once (`Desk::helper`): it would wait for the
/// crew's end, and the crew for the task under it.
struct Task(bool);

impl Task {
    fn enter() -> Self { Self(IN_TASK.with(|task| task.replace(true))) }
}

/// Whether the calling thread is in a task of a crew: a job of the pool that it would wait for
/// there may end up under a helper of that crew, which waits for the task (`Task`).
#[cfg(feature = "voracious_multithread")]
pub(crate) fn in_task() -> bool { IN_TASK.with(std::cell::Cell::get) }

impl Drop for Task {
    fn drop(&mut self) { IN_TASK.with(|task| task.set(self.0)) }
}

/// Where the threads of a crew find their work.
pub(crate) struct Desk {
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
    /// The helpers that came, and those that have left (`linger`).
    came: AtomicUsize,
    gone: AtomicUsize,
    /// The helpers that have left before the end (`PATIENCE`) since the last call.
    tired: AtomicUsize,
    /// Where the helpers sleep between two jobs.
    bed: Mutex<()>,
    bell: Condvar,
    caller: Thread,
    /// Whether other threads sort other keys meanwhile (`beside`).
    beside: bool,
}

/// Sends the helpers home when dropped, also when the sort panics.
struct End<'d>(&'d Desk);

impl Drop for End<'_> {
    fn drop(&mut self) { self.0.end(); }
}

/// Runs `work` with a crew of `t` threads, the calling thread among them, the
/// others created for it, when a job needs them.
pub(crate) fn with<R>(t: usize, work: impl FnOnce(&Crew) -> R) -> R {
    let desk = &Desk::new(t);
    std::thread::scope(|s| {
        let _end = End(desk);
        work(&Crew::new(desk, &|helpers| start(s, desk, helpers)))
    })
}

/// Runs `work` with a crew of the calling thread alone, one of several threads that
/// each sort a part of an array at the same time: the caches they share are not its
/// own (`Crew::beside`).
pub(crate) fn beside<R>(work: impl FnOnce(&Crew) -> R) -> R {
    let desk = &Desk { beside: true, ..Desk::new(1) };
    let _end = End(desk);
    work(&Crew::new(desk, &|_| ()))
}

/// Starts `helpers`, half of them left to the first one started, and so on: a
/// start costs its caller tens of microseconds. Without a thread that the system
/// refuses, the others do its tasks.
fn start<'s>(s: &'s Scope<'s, '_>, desk: &'s Desk, helpers: Range<usize>) {
    for (me, others) in halved(helpers) {
        let _ = std::thread::Builder::new().spawn_scoped(s, move || {
            start(s, desk, others);
            desk.helper(me);
        });
    }
}

/// The upper half of `helpers`, that of the others, and so on: the first helper of
/// each, and those it starts.
pub(crate) fn halved(helpers: Range<usize>) -> impl Iterator<Item = (usize, Range<usize>)> {
    let mut left = helpers;
    std::iter::from_fn(move || {
        let first = left.start + left.len() / 2;
        let others = first + 1..left.end;
        let some = !left.is_empty();
        left.end = first;
        some.then_some((first, others))
    })
}

/// As `with`, the others borrowed from the caller's rayon pool (the global
/// one outside of any): already running, they come at once if they are idle.
/// If they are busy, the calling thread does the work alone, then waits for
/// each to have seen that it is over.
#[cfg(any(test, feature = "voracious_multithread"))]
pub(crate) fn with_pool<R>(t: usize, work: impl FnOnce(&Crew) -> R) -> R {
    let desk = &Desk::new(t);
    rayon::in_place_scope(|s| {
        let call = |helpers| spawn(s, desk, helpers);
        let crew = Crew::new(desk, &call);
        let done = {
            let _end = End(desk);
            work(&crew)
        };
        desk.linger();
        done
    })
}

/// `start` on the threads of a rayon pool: the calling thread, which wakes a sleeping one at
/// each start, has its own task to do. With `Desk::linger`, 70 000 to a million keys of four
/// types, geometric means against each helper spawned by the calling thread: 0.92 to 0.98 of
/// the time on an Apple M2, 0.97 to 1.00 on a Core Ultra 185H, 0.98 to 0.99 on a Ryzen 9
/// 3950X, no case clearly longer.
#[cfg(any(test, feature = "voracious_multithread"))]
fn spawn<'s>(s: &rayon::Scope<'s>, desk: &'s Desk, helpers: Range<usize>) {
    for (me, others) in halved(helpers) {
        s.spawn(move |s| {
            spawn(s, desk, others);
            desk.helper(me);
        });
    }
}

/// `with_pool` if `pool`, else `with`: the user's sorts never create a thread.
pub(crate) fn team<R>(t: usize, pool: bool, work: impl FnOnce(&Crew) -> R) -> R {
    if pool {
        with_pool(t, work)
    } else {
        with(t, work)
    }
}

/// The threads of a sort whose caller names no number: one per core, and no more
/// than its rayon pool has with `pool` (a pool of 2 threads asks for a sort
/// on 2).
pub(crate) fn default_threads(pool: bool) -> usize {
    let cores = crate::cache::core_threads();
    if pool {
        cores.min(pool_threads())
    } else {
        cores
    }
}

/// The threads of the caller's rayon pool (the global one outside of any).
#[cfg(any(test, feature = "voracious_multithread"))]
fn pool_threads() -> usize { rayon::current_num_threads() }

/// Without rayon: no limit.
#[cfg(not(any(test, feature = "voracious_multithread")))]
fn pool_threads() -> usize { usize::MAX }

/// Without rayon: `with`.
#[cfg(not(any(test, feature = "voracious_multithread")))]
pub(crate) fn with_pool<R>(t: usize, work: impl FnOnce(&Crew) -> R) -> R { with(t, work) }

/// Dev builds: nanoseconds, over the jobs of several tasks since the last `waits`: spent
/// in their tasks; their durations times their tasks (what the tasks would spend with
/// no thread waiting); their durations; from a job's start to the start of each task
/// (the threads coming).
#[cfg(any(test, feature = "ab"))]
static WAITS: [AtomicU64; 4] =
    [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];

/// A step of a call (dev builds): its name (`job` for a job of several tasks), the
/// nanoseconds one thread worked alone before it, its duration and its tasks (jobs).
#[cfg(any(test, feature = "ab"))]
pub(crate) type Step = (&'static str, u64, u64, u64);

/// Dev builds: the steps since the last `steps`, in order, and when the last ended.
#[cfg(any(test, feature = "ab"))]
static STEPS: Mutex<(Vec<Step>, Option<std::time::Instant>)> = Mutex::new((Vec::new(), None));

/// Dev builds: adds to `STEPS` a step named `name`, ended now, after `job` nanoseconds on
/// `tasks` tasks.
#[cfg(any(test, feature = "ab"))]
fn step(name: &'static str, job: u64, tasks: u64) {
    let mut steps = STEPS.lock().expect("gargantua: lock");
    let now = std::time::Instant::now();
    let alone = steps.1.map_or(0, |t| (now - t).as_nanos() as u64).saturating_sub(job);
    steps.0.push((name, alone, job, tasks));
    steps.1 = Some(now);
}

/// Marks the end of what the calling thread did alone since the last step, as `name`
/// (dev builds; nothing otherwise).
#[inline(always)]
pub(crate) fn mark(_name: &'static str) {
    #[cfg(any(test, feature = "ab"))]
    step(_name, 0, 0);
}

/// Dev builds: the steps of `STEPS`, then the time alone since the last one as `end`;
/// emptied, the clock started again.
#[cfg(any(test, feature = "ab"))]
pub(crate) fn steps() -> Vec<Step> {
    step("end", 0, 0);
    std::mem::take(&mut STEPS.lock().expect("gargantua: lock").0)
}

/// Dev builds: the four times of `WAITS`, set back to zero.
#[cfg(any(test, feature = "ab"))]
pub(crate) fn waits() -> [u64; 4] { [0, 1, 2, 3].map(|i| WAITS[i].swap(0, Ordering::Relaxed)) }

impl<'s> Crew<'s> {
    fn new(desk: &'s Desk, start: &'s (dyn Fn(Range<usize>) + Sync)) -> Self {
        Self { desk, start, started: AtomicUsize::new(1) }
    }

    /// The threads, the calling one among them.
    pub(crate) fn threads(&self) -> usize { self.desk.t }

    /// Whether other threads work beside this crew's, on other keys: a cache that
    /// several cores share is then not this crew's alone.
    pub(crate) fn beside(&self) -> bool { self.desk.beside }

    /// The threads worth calling to read or write `bytes` once: those there already,
    /// or more if the work is worth starting them.
    pub(crate) fn light(&self, bytes: usize) -> usize { self.light_with(bytes, 0) }

    /// `light`, when each thread costs more than its start: what `own` bytes read once cost, if
    /// that is more.
    pub(crate) fn light_with(&self, bytes: usize, own: usize) -> usize {
        let worth = (bytes / START_BYTES.max(own)).isqrt();
        worth.max(self.there()).min(self.desk.t)
    }

    /// The threads there, the calling one among them.
    pub(crate) fn there(&self) -> usize {
        self.started.load(Ordering::Relaxed) - self.desk.tired.load(Ordering::Relaxed)
    }

    /// Calls `work` once with each number below `tasks` (the threads at
    /// most), on the threads that come; returns when every call has returned.
    /// A panic of `work` goes on here, once the other tasks are done. Called
    /// by the crew's calling thread, never from a task.
    pub(crate) fn run(&self, tasks: usize, work: &(dyn Fn(usize) + Sync)) {
        if tasks <= 1 {
            return (0..tasks).for_each(work);
        }
        #[cfg(any(test, feature = "ab"))]
        return self.timed(tasks, work);
        #[cfg(not(any(test, feature = "ab")))]
        self.desk.run(tasks, work, || self.call(tasks));
    }

    /// `run`, its times added to `WAITS` (dev builds: how long the threads of a job
    /// wait for its longest task).
    #[cfg(any(test, feature = "ab"))]
    fn timed(&self, tasks: usize, work: &(dyn Fn(usize) + Sync)) {
        let ns = |t: std::time::Instant| t.elapsed().as_nanos() as u64;
        let start = std::time::Instant::now();
        let work = |i| {
            WAITS[3].fetch_add(ns(start), Ordering::Relaxed);
            let t = std::time::Instant::now();
            work(i);
            WAITS[0].fetch_add(ns(t), Ordering::Relaxed);
        };
        self.desk.run(tasks, &work, || self.call(tasks));
        WAITS[1].fetch_add(ns(start) * tasks as u64, Ordering::Relaxed);
        WAITS[2].fetch_add(ns(start), Ordering::Relaxed);
        step("job", ns(start), tasks as u64);
    }

    /// Starts the helpers that are not there yet, up to `threads` threads: ahead of a
    /// job, while the calling one prepares it.
    pub(crate) fn call(&self, threads: usize) {
        self.started.fetch_sub(self.desk.tired.swap(0, Ordering::Relaxed), Ordering::Relaxed);
        let there = self.started.fetch_max(threads, Ordering::Relaxed);
        (self.start)(there..threads.max(there));
    }
}

impl Desk {
    pub(crate) fn new(t: usize) -> Self {
        Self {
            t: t.max(1),
            news: AtomicU64::new(0),
            job: RwLock::new(None),
            taken: (0..t).map(|_| AtomicU32::new(0)).collect(),
            done: AtomicUsize::new(0),
            panic: Mutex::new(None),
            over: AtomicBool::new(false),
            came: AtomicUsize::new(0),
            gone: AtomicUsize::new(0),
            tired: AtomicUsize::new(0),
            bed: Mutex::new(()),
            bell: Condvar::new(),
            caller: std::thread::current(),
            beside: false,
        }
    }

    /// `Crew::run` for two tasks or more; `call` brings the helpers that are not there
    /// yet, the job known.
    pub(crate) fn run(&self, tasks: usize, work: &(dyn Fn(usize) + Sync), call: impl FnOnce()) {
        assert!(tasks <= self.t, "gargantua: {} tasks for {} threads", tasks, self.t);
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
        // The job goes on whatever happens: its tasks may have begun.
        if let Err(p) = catch_unwind(AssertUnwindSafe(call)) {
            self.panic.lock().expect("gargantua: lock").get_or_insert(p);
        }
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
    pub(crate) fn helper(&self, me: usize) {
        // The others do its tasks, the calling thread at least (`Task`).
        if IN_TASK.with(std::cell::Cell::get) {
            return;
        }
        self.came.fetch_add(1, Ordering::Relaxed);
        let mut last = 0;
        while let Some(news) = self.wait_news(last) {
            self.help(news, me);
            last = news;
        }
        self.gone.fetch_add(1, Ordering::Release);
    }

    /// Tells the helpers that the crew is over.
    pub(crate) fn end(&self) {
        self.over.store(true, Ordering::Release);
        self.wake();
    }

    /// Waits for the helpers that came to leave, for `SPINS` turns at most, and says whether
    /// they have: they are awake, and the pool's scope would put the calling thread to sleep
    /// until the last one has left. Those that have not started, in a busy pool, are left to
    /// the scope.
    #[cfg(any(test, feature = "voracious_multithread"))]
    pub(crate) fn linger(&self) -> bool {
        (0..SPINS).any(|_| {
            let left = self.gone.load(Ordering::Acquire) >= self.came.load(Ordering::Relaxed);
            if !left {
                std::hint::spin_loop();
            }
            left
        })
    }

    /// Waits for a job after `last`; `None` at the crew's end, or after `PATIENCE`.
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
            let (woken, wait) = self.bell.wait_timeout(bed, PATIENCE).expect("gargantua: lock");
            // Said with the lock held: the next job, whose news come before the lock is taken
            // (`wake`), counts this helper among those to call.
            if wait.timed_out() && look().is_none() {
                self.tired.fetch_add(1, Ordering::Relaxed);
                return None;
            }
            bed = woken;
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
            let task = || {
                let _task = Task::enter();
                work(i)
            };
            if let Err(p) = catch_unwind(AssertUnwindSafe(task)) {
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
