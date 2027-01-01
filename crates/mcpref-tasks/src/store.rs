//! Runs tasks, and keeps them in memory.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use mcpref_core::{Answer, Caller, Job, JobContext, JobEnd, TaskControl, TaskProvider, Waiting};
use rmcp::ErrorData;
use rmcp::model::{
    DetailedTask, ElicitRequest, ElicitRequestParams, InputRequest, InputResponses, Task,
};
use rmcp::task_manager::{TaskContext, TaskExit, TaskManager, TaskOptions};
use serde_json::Value;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};

/// How many tasks are kept, running or not. Their results are in memory.
const MOST_KEPT: usize = 1000;

/// How many of those one verified caller may have, so that it cannot shut out the others.
const MOST_KEPT_EACH: usize = MOST_KEPT / 10;

/// How much the tasks may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// How many tasks may run at once, from 1 to [`Limits::MOST_TASKS`].
    pub tasks: usize,
    /// The longest that any task may take, whatever its author allows.
    pub lifetime: Duration,
    /// How long a task can still be read after it has ended.
    pub kept: Duration,
}

impl Limits {
    /// The most tasks that can run at once. Each has a thread of its own, as the calls have.
    pub const MOST_TASKS: u16 = 128;
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            tasks: 32,
            lifetime: Duration::from_secs(3600),
            kept: Duration::from_secs(600),
        }
    }
}

/// Tasks in memory. A restart loses them, and another copy of the server does not know them.
pub struct MemoryTasks {
    limits: Limits,
    places: Arc<Semaphore>,
    /// How many tasks of one verified caller may run at once: half of all, so that others can start one too.
    most_each: usize,
    /// How many places each verified caller has.
    running: Arc<Mutex<Running>>,
    kept: Arc<Mutex<BTreeMap<String, Kept>>>,
}

/// `TaskManager` finds a task by its ID alone, and drops an old one only when another request comes. So each
/// task has a manager of its own here, beside its owner, and is dropped with it.
struct Kept {
    manager: TaskManager,
    owner: Caller,
    writes: bool,
    created: Instant,
    ended: Option<Instant>,
    lifetime: Duration,
}

impl Default for MemoryTasks {
    fn default() -> Self {
        Self::new(Limits::default())
    }
}

type Tasks = BTreeMap<String, Kept>;

fn lock(kept: &Mutex<Tasks>) -> MutexGuard<'_, Tasks> {
    kept.lock().unwrap_or_else(PoisonError::into_inner)
}

impl MemoryTasks {
    /// No tasks yet.
    pub fn new(limits: Limits) -> Self {
        let places = limits.tasks.clamp(1, usize::from(Limits::MOST_TASKS));
        Self {
            limits,
            places: Arc::new(Semaphore::new(places)),
            most_each: places.div_ceil(2),
            running: Arc::default(),
            kept: Arc::default(),
        }
    }

    /// Gives the manager of a task to its owner. Anybody else gets the same answer as for no task.
    fn find<T>(
        &self,
        id: &str,
        caller: &Caller,
        use_it: impl FnOnce(&Kept) -> Result<T, ErrorData>,
    ) -> Result<T, ErrorData> {
        let kept = lock(&self.kept);
        kept.get(id)
            .filter(|task| task.is_for(caller))
            .ok_or_else(|| ErrorData::invalid_params("unknown task; it may have expired", None))
            .and_then(use_it)
    }

    /// Whether a caller has as many tasks as one may have, running or kept. Without a verified name, nobody can
    /// tell the callers apart, so then only the limits for all of them count.
    fn has_its_share(&self, caller: &Caller, kept: &Tasks) -> bool {
        if !caller.is_verified() {
            return false;
        }
        let own = kept.values().filter(|task| task.owner == *caller);
        // Not the tasks that run, because work that blocks keeps its place after its task has ended.
        let busy = running(&self.running).get(caller.name()).copied();
        busy.unwrap_or_default() >= self.most_each || own.count() >= MOST_KEPT_EACH
    }

    fn place(&self, owner: &Caller) -> Option<Place> {
        let permit = Arc::clone(&self.places).try_acquire_owned().ok()?;
        Some(Place::new(permit, &self.running, owner))
    }

    fn begin(&self, job: Job) -> Option<Task> {
        let mut kept = lock(&self.kept);
        if kept.len() >= MOST_KEPT || self.has_its_share(&job.owner, &kept) {
            return None;
        }
        let place = self.place(&job.owner)?;
        let lifetime = job.lifetime.min(self.limits.lifetime);
        let manager = TaskManager::new();
        let (running, ended) = oneshot::channel::<()>();
        // This store ends and drops the tasks itself, so the manager has no time of its own.
        let options = TaskOptions::new().with_ttl_ms(None);
        let mut task = manager.spawn(options, |context| {
            let control = Control {
                context,
                answered: AtomicBool::new(false),
            };
            let job = (job.run)(JobContext::new(lifetime, Arc::new(control), place));
            Box::pin(async move {
                // Dropped when the work has ended, in whatever way.
                let _running = running;
                match job.await {
                    JobEnd::Done(result) => Ok(result),
                    JobEnd::Failed(error) => Err(TaskExit::Error(error)),
                    JobEnd::Cancelled => Err(TaskExit::Cancelled),
                }
            })
        });
        let entry = Kept {
            manager,
            owner: job.owner,
            writes: job.writes,
            created: Instant::now(),
            ended: None,
            lifetime,
        };
        task.ttl_ms = Some(entry.time_to_live(self.limits.kept));
        kept.insert(task.task_id.clone(), entry);
        drop(kept);
        tokio::spawn(forget(
            Arc::clone(&self.kept),
            task.task_id.clone(),
            ended,
            self.limits.kept,
        ));
        Some(task)
    }
}

/// How many places each verified caller has, by its name.
type Running = BTreeMap<String, usize>;

fn running(all: &Mutex<Running>) -> MutexGuard<'_, Running> {
    all.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A place among the running tasks, which counts for its caller until the work has really ended.
struct Place {
    _permit: OwnedSemaphorePermit,
    running: Arc<Mutex<Running>>,
    /// `None` without a verified name.
    owner: Option<String>,
}

impl Place {
    fn new(permit: OwnedSemaphorePermit, all: &Arc<Mutex<Running>>, owner: &Caller) -> Self {
        let owner = owner.is_verified().then(|| owner.name().to_owned());
        if let Some(owner) = &owner {
            *running(all).entry(owner.clone()).or_default() += 1;
        }
        Self {
            _permit: permit,
            running: Arc::clone(all),
            owner,
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let Some(owner) = self.owner.take() else {
            return;
        };
        let mut all = running(&self.running);
        let left = all.get(&owner).map_or(0, |count| count.saturating_sub(1));
        if left == 0 {
            all.remove(&owner);
        } else {
            all.insert(owner, left);
        }
    }
}

/// Drops a task some time after it has ended, also if no request comes.
async fn forget(kept: Arc<Mutex<Tasks>>, id: String, ended: oneshot::Receiver<()>, time: Duration) {
    let _ = ended.await;
    if let Some(task) = lock(&kept).get_mut(&id) {
        task.ended = Some(Instant::now());
    }
    tokio::time::sleep(time).await;
    lock(&kept).remove(&id);
}

impl Kept {
    /// A name that no token proves can be claimed by anybody, so then only the ID protects the task. It
    /// cannot be guessed.
    fn is_for(&self, caller: &Caller) -> bool {
        !self.owner.is_verified() || self.owner == *caller
    }

    /// How long the client can read the task, counted from its start, in milliseconds.
    fn time_to_live(&self, kept: Duration) -> u64 {
        let took = self
            .ended
            .map_or(self.lifetime, |ended| ended.duration_since(self.created));
        u64::try_from(took.saturating_add(kept).as_millis()).unwrap_or(u64::MAX)
    }
}

impl TaskProvider for MemoryTasks {
    fn start(&self, job: Job) -> Answer<'_, Option<Task>> {
        Box::pin(async { Ok(self.begin(job)) })
    }

    fn get<'a>(&'a self, id: &'a str, caller: &'a Caller) -> Answer<'a, DetailedTask> {
        Box::pin(async {
            self.find(id, caller, |found| {
                let mut shown = found.manager.get_task(id)?;
                shown.task.ttl_ms = Some(found.time_to_live(self.limits.kept));
                Ok(shown)
            })
        })
    }

    fn writes<'a>(&'a self, id: &'a str, caller: &'a Caller) -> Answer<'a, bool> {
        Box::pin(async { self.find(id, caller, |found| Ok(found.writes)) })
    }

    fn reply<'a>(
        &'a self,
        id: &'a str,
        caller: &'a Caller,
        replies: InputResponses,
    ) -> Answer<'a, ()> {
        Box::pin(async { self.find(id, caller, |found| found.manager.update_task(id, replies)) })
    }

    fn cancel<'a>(&'a self, id: &'a str, caller: &'a Caller) -> Answer<'a, ()> {
        Box::pin(async { self.find(id, caller, |found| found.manager.cancel_task(id)) })
    }
}

struct Control {
    context: TaskContext,
    answered: AtomicBool,
}

impl TaskControl for Control {
    fn ask(&self, key: String, question: ElicitRequestParams) -> Waiting<'_, Option<Value>> {
        Box::pin(async {
            let question = InputRequest::Elicitation(ElicitRequest::new(question));
            let reply = self.context.request_input(key, question).await.ok();
            if reply.is_some() {
                self.answered.store(true, Ordering::Relaxed);
            }
            reply
        })
    }

    fn was_answered(&self) -> bool {
        self.answered.load(Ordering::Relaxed)
    }

    fn say(&self, message: String) {
        self.context.set_status_message(message);
    }

    fn cancelled(&self) -> Waiting<'_, ()> {
        Box::pin(self.context.cancelled())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Work that never ends, and keeps its place.
    async fn stay(given: JobContext) -> JobEnd {
        let _given = given;
        std::future::pending().await
    }

    fn job(run: fn(JobContext) -> Waiting<'static, JobEnd>) -> Job {
        Job {
            owner: Caller::claimed("test"),
            lifetime: Duration::from_secs(3600),
            writes: false,
            run: Box::new(run),
        }
    }

    /// `TaskManager` would end a task after five minutes, and drop it five minutes later. That takes too
    /// long to watch, so this looks at the time that it was given.
    #[tokio::test]
    async fn the_manager_has_no_time_limit_of_its_own() {
        let tasks = MemoryTasks::default();
        let task = tasks.begin(job(|given| Box::pin(stay(given)))).unwrap();
        let shown = lock(&tasks.kept)[&task.task_id]
            .manager
            .get_task(&task.task_id);
        assert_eq!(shown.unwrap().task.ttl_ms, None);
    }

    /// Ended tasks have no place among those that run, and still use memory.
    #[tokio::test]
    async fn the_tasks_that_are_kept_have_a_limit() {
        let tasks = MemoryTasks::default();
        let short = || job(|_| Box::pin(std::future::ready(JobEnd::Cancelled)));
        for number in 0..MOST_KEPT {
            assert!(tasks.begin(short()).is_some(), "{number}");
        }
        assert!(tasks.begin(short()).is_none());
    }

    fn job_of(owner: &str, run: fn(JobContext) -> Waiting<'static, JobEnd>) -> Job {
        let owner = Caller::verified(owner);
        Job { owner, ..job(run) }
    }

    /// What work that blocks still holds. Only one test uses it.
    static HELD: Mutex<Vec<JobContext>> = Mutex::new(Vec::new());

    /// The task is cancelled at once, and its work keeps the place.
    fn leave(given: JobContext) -> Waiting<'static, JobEnd> {
        HELD.lock().unwrap().push(given);
        Box::pin(std::future::ready(JobEnd::Cancelled))
    }

    async fn all_end(tasks: &MemoryTasks) {
        while lock(&tasks.kept).values().any(|task| task.ended.is_none()) {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn one_caller_cannot_shut_out_the_others() {
        let tasks = MemoryTasks::default();
        let short = |owner| job_of(owner, |_| Box::pin(std::future::ready(JobEnd::Cancelled)));
        let mut started = 0;
        while tasks.begin(short("ana")).is_some() {
            started += 1;
            // Lets it end, so that it is only kept.
            all_end(&tasks).await;
        }
        assert_eq!(started, MOST_KEPT_EACH);
        assert!(tasks.begin(short("ben")).is_some());

        let tasks = MemoryTasks::default();
        let long = |owner| job_of(owner, |given| Box::pin(stay(given)));
        let started = (0..100).filter(|_| tasks.begin(long("ana")).is_some());
        assert_eq!(started.count(), 16);
        assert!(tasks.begin(long("ben")).is_some());

        // The tasks have ended, and their work goes on.
        let tasks = MemoryTasks::default();
        let blocks = |owner| job_of(owner, leave);
        for _ in 0..16 {
            assert!(tasks.begin(blocks("ana")).is_some());
        }
        all_end(&tasks).await;
        assert!(tasks.begin(blocks("ana")).is_none());
        assert!(tasks.begin(blocks("ben")).is_some());
        HELD.lock().unwrap().clear();
        assert!(running(&tasks.running).is_empty());
        assert!(tasks.begin(blocks("ana")).is_some());
    }

    #[tokio::test]
    async fn a_limit_of_no_tasks_still_lets_one_run() {
        let tasks = MemoryTasks::new(Limits {
            tasks: 0,
            ..Limits::default()
        });
        assert!(tasks.begin(job(|given| Box::pin(stay(given)))).is_some());
        assert!(tasks.begin(job(|given| Box::pin(stay(given)))).is_none());
    }
}
