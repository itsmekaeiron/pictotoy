//! Batch conversion: a shared worker pool, memory-aware admission, pause/cancel, and progress
//! events.
//!
//! One [`Scheduler`] serves every batch. Each batch has a dispatcher thread that walks its items
//! in queue order and hands one to the rayon pool when a worker slot is free and the item's
//! estimated working memory fits the budget, so a folder of 100 MP images can't exhaust RAM while
//! small files still run in parallel. An item larger than the whole budget runs on its own.
//!
//! Items check in between pipeline stages: that is where progress is reported, where a paused
//! batch waits, and where a cancelled item stops. A stage that has started (an encode, say)
//! always finishes, and no file is written after a cancel.

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::Instant,
};

use serde::Serialize;

use crate::{
    error::{self, Error, UiError},
    pipeline::{self, ConvertReport, ConvertSettings, OutputSettings, Stage},
};

pub type BatchId = u64;

/// One file to convert and a guess at the memory converting it needs.
#[derive(Debug, Clone)]
pub struct JobItem {
    pub path: PathBuf,
    pub weight: u64,
    /// The people to retouch, as the user picked them; `None` finds every face.
    pub subjects: Option<Vec<crate::faces::Subject>>,
    /// This photo's own look and retouch; `None` uses the batch's.
    pub edits: Option<pipeline::PhotoEdits>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum ItemState {
    Running { stage: Stage, progress: f32 },
    Paused,
    Done { report: ConvertReport },
    Failed { error: UiError },
    Cancelled,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemEvent {
    pub batch_id: BatchId,
    pub index: usize,
    pub path: PathBuf,
    #[serde(flatten)]
    pub state: ItemState,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchSummary {
    pub batch_id: BatchId,
    pub done: usize,
    pub skipped: usize,
    pub failed: usize,
    pub cancelled: usize,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone)]
pub enum Event {
    Item(ItemEvent),
    Finished(BatchSummary),
}

pub type Emit = Arc<dyn Fn(Event) + Send + Sync>;

#[derive(Default)]
struct Load {
    running: usize,
    used: u64,
}

pub struct Scheduler {
    pool: rayon::ThreadPool,
    slots: usize,
    budget: u64,
    load: Mutex<Load>,
    /// Woken on every change that could unblock someone: a slot freeing, pause, resume, cancel.
    changed: Condvar,
    next_id: AtomicU64,
}

impl Scheduler {
    pub fn new(slots: usize, budget: u64) -> Arc<Self> {
        let slots = slots.max(1);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(slots)
            .thread_name(|i| format!("pictotoy-worker-{i}"))
            .build()
            .expect("worker pool");
        Arc::new(Self {
            pool,
            slots,
            budget: budget.max(1),
            load: Mutex::default(),
            changed: Condvar::new(),
            next_id: AtomicU64::new(1),
        })
    }

    /// Workers: one per core, up to 8 (encoders parallelize internally too). Memory: half of RAM.
    pub fn for_this_machine() -> Arc<Self> {
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        let budget = physical_memory().map(|m| m / 2).unwrap_or(4 << 30).max(1 << 30);
        Self::new(cores.min(8), budget)
    }

    fn lock(&self) -> MutexGuard<'_, Load> {
        self.load.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait<'a>(&self, guard: MutexGuard<'a, Load>) -> MutexGuard<'a, Load> {
        self.changed.wait(guard).unwrap_or_else(|e| e.into_inner())
    }

    fn notify(&self) {
        // Take the lock so a waiter between its check and its wait can't miss this.
        drop(self.lock());
        self.changed.notify_all();
    }

    /// Start converting `items` in order. Events arrive through `emit`, from worker threads.
    pub fn start(
        self: &Arc<Self>,
        items: Vec<JobItem>,
        settings: ConvertSettings,
        output: OutputSettings,
        emit: Emit,
    ) -> Arc<Batch> {
        self.start_with(items, settings, output, emit, false)
    }

    pub(crate) fn start_with(
        self: &Arc<Self>,
        items: Vec<JobItem>,
        settings: ConvertSettings,
        output: OutputSettings,
        emit: Emit,
        paused: bool,
    ) -> Arc<Batch> {
        let batch = Arc::new(Batch {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            scheduler: self.clone(),
            paths: items.iter().map(|i| i.path.clone()).collect(),
            paused: AtomicBool::new(paused),
            cancelled: AtomicBool::new(false),
            cancelled_items: Mutex::default(),
            outstanding: AtomicUsize::new(0),
            finished: AtomicBool::new(false),
            claimed: Mutex::default(),
            counts: Counts::default(),
        });
        let b = batch.clone();
        let job = Arc::new(Job { settings, output, emit });
        std::thread::Builder::new()
            .name(format!("pictotoy-batch-{}", batch.id))
            .spawn(move || b.dispatch(items, job))
            .expect("batch thread");
        batch
    }
}

struct Job {
    settings: ConvertSettings,
    output: OutputSettings,
    emit: Emit,
}

#[derive(Default)]
struct Counts {
    done: AtomicUsize,
    skipped: AtomicUsize,
    failed: AtomicUsize,
    cancelled: AtomicUsize,
}

pub struct Batch {
    id: BatchId,
    scheduler: Arc<Scheduler>,
    paths: Vec<PathBuf>,
    paused: AtomicBool,
    cancelled: AtomicBool,
    cancelled_items: Mutex<HashSet<usize>>,
    /// Items handed to the pool and not yet finished. Changed only under the scheduler lock.
    outstanding: AtomicUsize,
    finished: AtomicBool,
    claimed: Mutex<HashSet<PathBuf>>,
    counts: Counts,
}

impl Batch {
    pub fn id(&self) -> BatchId {
        self.id
    }

    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
        self.scheduler.notify();
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
        self.scheduler.notify();
    }

    /// Cancel the whole batch, or only the items for `paths`.
    pub fn cancel(&self, paths: Option<&[PathBuf]>) {
        match paths {
            None => self.cancelled.store(true, Ordering::SeqCst),
            Some(paths) => {
                let mut set = self.cancelled_items.lock().unwrap_or_else(|e| e.into_inner());
                set.extend(self.paths.iter().enumerate().filter(|(_, p)| paths.contains(p)).map(|(i, _)| i));
            }
        }
        self.scheduler.notify();
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::SeqCst)
    }

    /// Block until every item has finished or been cancelled.
    pub fn wait(&self) {
        let mut load = self.scheduler.lock();
        while !self.is_finished() {
            load = self.scheduler.wait(load);
        }
    }

    fn is_cancelled(&self, index: usize) -> bool {
        self.cancelled.load(Ordering::SeqCst)
            || self.cancelled_items.lock().unwrap_or_else(|e| e.into_inner()).contains(&index)
    }

    fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    fn event(&self, job: &Job, index: usize, state: ItemState) {
        (job.emit)(Event::Item(ItemEvent { batch_id: self.id, index, path: self.paths[index].clone(), state }));
    }

    fn dispatch(self: Arc<Self>, items: Vec<JobItem>, job: Arc<Job>) {
        let started = Instant::now();
        let sched = self.scheduler.clone();
        for (index, item) in items.into_iter().enumerate() {
            let weight = item.weight.min(sched.budget);
            let mut load = sched.lock();
            let admitted = loop {
                if self.is_cancelled(index) {
                    break false;
                }
                let fits = load.used + weight <= sched.budget || load.running == 0;
                if !self.is_paused() && load.running < sched.slots && fits {
                    load.running += 1;
                    load.used += weight;
                    self.outstanding.fetch_add(1, Ordering::SeqCst);
                    break true;
                }
                load = sched.wait(load);
            };
            drop(load);
            if !admitted {
                self.counts.cancelled.fetch_add(1, Ordering::Relaxed);
                self.event(&job, index, ItemState::Cancelled);
                continue;
            }
            let (batch, job) = (self.clone(), job.clone());
            sched.pool.spawn(move || {
                let own = item.edits.as_ref().map(|e| e.apply(&job.settings));
                batch.run(index, &item.path, item.subjects.as_deref(), own.as_ref().unwrap_or(&job.settings), &job);
                let sched = &batch.scheduler;
                let mut load = sched.lock();
                load.running -= 1;
                load.used -= weight;
                batch.outstanding.fetch_sub(1, Ordering::SeqCst);
                drop(load);
                sched.changed.notify_all();
            });
        }

        let mut load = sched.lock();
        while self.outstanding.load(Ordering::SeqCst) > 0 {
            load = sched.wait(load);
        }
        drop(load);
        let c = &self.counts;
        (job.emit)(Event::Finished(BatchSummary {
            batch_id: self.id,
            done: c.done.load(Ordering::Relaxed),
            skipped: c.skipped.load(Ordering::Relaxed),
            failed: c.failed.load(Ordering::Relaxed),
            cancelled: c.cancelled.load(Ordering::Relaxed),
            elapsed_ms: started.elapsed().as_millis() as u64,
        }));
        self.finished.store(true, Ordering::SeqCst);
        sched.notify();
    }

    fn run(&self, index: usize, path: &std::path::Path, subjects: Option<&[crate::faces::Subject]>, settings: &ConvertSettings, job: &Job) {
        let upscaling = settings.upscale.is_some();
        let checkpoint = |stage: Stage, fraction: f32| -> error::Result<()> {
            if self.is_paused() && !self.is_cancelled(index) {
                self.event(job, index, ItemState::Paused);
                let sched = &self.scheduler;
                let mut load = sched.lock();
                while self.is_paused() && !self.is_cancelled(index) {
                    load = sched.wait(load);
                }
            }
            if self.is_cancelled(index) {
                return Err(Error::Cancelled);
            }
            self.event(job, index, ItemState::Running { stage, progress: stage.progress_at(fraction, upscaling) });
            Ok(())
        };
        let cx = pipeline::Context { checkpoint: &checkpoint, claimed: &self.claimed };
        let result = error::catch(|| pipeline::convert_in(path, settings, &job.output, &cx, subjects));
        let c = &self.counts;
        let state = match result {
            Ok(report) => {
                if report.output.is_some() { &c.done } else { &c.skipped }.fetch_add(1, Ordering::Relaxed);
                ItemState::Done { report }
            }
            Err(Error::Cancelled) => {
                c.cancelled.fetch_add(1, Ordering::Relaxed);
                ItemState::Cancelled
            }
            Err(error) => {
                c.failed.fetch_add(1, Ordering::Relaxed);
                ItemState::Failed { error: UiError::from(&error) }
            }
        };
        self.event(job, index, state);
    }
}

#[cfg(windows)]
fn physical_memory() -> Option<u64> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status.ullTotalPhys)
}

#[cfg(unix)]
fn physical_memory() -> Option<u64> {
    let (pages, size) = unsafe { (libc::sysconf(libc::_SC_PHYS_PAGES), libc::sysconf(libc::_SC_PAGESIZE)) };
    (pages > 0 && size > 0).then(|| pages as u64 * size as u64)
}

#[cfg(not(any(windows, unix)))]
fn physical_memory() -> Option<u64> {
    None
}
