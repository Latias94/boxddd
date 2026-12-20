use super::*;

/// Work performed by a native step task.
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum TaskType {
    Pairs,
    Collide,
    TreeRebuild,
    IslandSplit,
    Solver,
    Finalize,
    Continuous,
    Sensors,
    Unknown(u32),
}
impl From<ffi::b3TaskType> for TaskType {
    fn from(value: ffi::b3TaskType) -> Self {
        match value {
            ffi::b3TaskType_b3_taskPairs => Self::Pairs,
            ffi::b3TaskType_b3_taskCollide => Self::Collide,
            ffi::b3TaskType_b3_taskTreeRebuild => Self::TreeRebuild,
            ffi::b3TaskType_b3_taskIslandSplit => Self::IslandSplit,
            ffi::b3TaskType_b3_taskSolver => Self::Solver,
            ffi::b3TaskType_b3_taskFinalize => Self::Finalize,
            ffi::b3TaskType_b3_taskContinuous => Self::Continuous,
            ffi::b3TaskType_b3_taskSensors => Self::Sensors,
            other => Self::Unknown(other),
        }
    }
}

/// A single-use task, valid only during the current dispatch.
pub struct Task<'a> {
    raw: ffi::b3Task,
    done: &'a mut bool,
}
// SAFETY: Box3D allows any thread to run a batch task. The unique completion
// slot and the scoped dispatch prevent duplicate execution and use after ContinueStep.
unsafe impl Send for Task<'_> {}
impl Task<'_> {
    pub fn task_type(&self) -> TaskType {
        self.raw.type_.into()
    }
    /// Whether Box3D permits this task to overlap a later phase. Scoped dispatch
    /// always joins it before returning the batch to Box3D.
    pub fn is_deferred(&self) -> bool {
        self.raw.deferred
    }
    /// Runs the task once on the calling thread.
    pub fn run(self) {
        // Worker callbacks may drop thread-local owners. Inline tasks merge
        // their cleanup into the outer step frame instead.
        let _frame = callback_state::OwnerCallFrame::enter();
        // SAFETY: the world remains locked and its step context lives through dispatch.
        unsafe { (self.raw.fcn.expect("Box3D returned an empty task"))(self.raw.context) };
        *self.done = true;
    }
}

/// Independent work for one phase. Iterate by value to move tasks onto scoped threads.
pub struct TaskBatch<'a> {
    tasks: std::slice::Iter<'a, ffi::b3Task>,
    done: std::slice::IterMut<'a, bool>,
    joins: &'a [ffi::b3Task],
}
// SAFETY: The native task descriptors are immutable for the whole dispatch.
// The iterator transfers unique completion slots and never shares its cursor.
unsafe impl Send for TaskBatch<'_> {}

impl TaskBatch<'_> {
    /// Earlier deferred tasks whose results are needed at this barrier. Scoped
    /// dispatch has already joined them, so these are informational only.
    pub fn join_tasks(&self) -> impl ExactSizeIterator<Item = TaskType> + '_ {
        self.joins.iter().map(|task| task.type_.into())
    }
}
impl<'a> Iterator for TaskBatch<'a> {
    type Item = Task<'a>;
    fn next(&mut self) -> Option<Task<'a>> {
        Some(Task {
            raw: *self.tasks.next()?,
            done: self.done.next()?,
        })
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.tasks.size_hint()
    }
}
impl ExactSizeIterator for TaskBatch<'_> {}

impl World {
    /// Drives Box3D's pull model. Complete each batch inside the closure. Unrun
    /// tasks are completed inline, even after a scheduler panic. In that case
    /// the step finishes serially and the outcome reports `CallbackPanicked`.
    /// Dispatch runs in callback scope. The same `1..=1024` sub-step limit
    /// applies as for [`World::step`].
    ///
    /// ```
    /// # let f = boxddd::Foundation::initialize_default()?;
    /// # let mut world = f.create_world(f.world_def())?;
    /// world.step_with_tasks(1.0 / 60.0, 4, |batch| {
    ///     std::thread::scope(|scope| {
    ///         for task in batch { scope.spawn(move || task.run()); }
    ///     });
    /// })?.into_result()?;
    /// # Ok::<(), boxddd::Error>(())
    /// ```
    pub fn step_with_tasks(
        &mut self,
        time_step: f32,
        sub_step_count: i32,
        mut dispatch: impl for<'a> FnMut(TaskBatch<'a>),
    ) -> Result<StepOutcome> {
        self.drive_step(time_step, sub_step_count, |world, invocation| {
            let mut batch = unsafe { ffi::b3World_BeginStep(world, time_step, sub_step_count) };
            let mut dispatch_panicked = false;
            while batch.count > 0 {
                // SAFETY: the native step context owns these arrays until ContinueStep.
                let tasks =
                    unsafe { std::slice::from_raw_parts(batch.tasks, batch.count as usize) };
                let joins = if batch.joinCount == 0 {
                    &[][..]
                } else {
                    unsafe { std::slice::from_raw_parts(batch.joinTasks, batch.joinCount as usize) }
                };
                // B3_STEP_TASK_CAPACITY. Track completion outside the closure so even
                // mem::forget(task) cannot strand a locked world.
                let mut completed = [false; ffi::B3_MAX_WORKERS as usize + 2];
                let mut overflow;
                let done = if tasks.len() <= completed.len() {
                    &mut completed[..tasks.len()]
                } else {
                    overflow = vec![false; tasks.len()];
                    &mut overflow[..]
                };
                if !dispatch_panicked
                    && callback_state::contain_panic(|| {
                        let _guard = callback_state::CallbackGuard::enter();
                        dispatch(TaskBatch {
                            tasks: tasks.iter(),
                            done: done.iter_mut(),
                            joins,
                        });
                    })
                    .is_err()
                {
                    dispatch_panicked = true;
                }
                for (&raw, done) in tasks.iter().zip(done) {
                    if !*done {
                        Task { raw, done }.run();
                    }
                }
                batch = unsafe { ffi::b3World_ContinueStep(world) };
            }
            // A failed invocation suppresses physics callbacks. Keep them live
            // throughout serial fallback, including the final ContinueStep.
            if dispatch_panicked {
                invocation.record(callback_state::CallbackFailure::Panicked);
            }
        })
    }
}
