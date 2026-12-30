use crate::{console::write, platform, task::*};
use core::{
    ptr::null_mut,
    sync::atomic::{AtomicU32, Ordering::SeqCst},
};

// Queue links live in stable task storage. A blocked channel waiter uses
// the same links only after leaving the run queue.
pub struct Queue {
    head: *mut Task,
    tail: *mut Task,
}
impl Queue {
    pub const fn new() -> Self {
        Self {
            head: null_mut(),
            tail: null_mut(),
        }
    }
    pub fn push(&mut self, t: *mut Task) {
        // SAFETY: IRQs masked; tasks stay allocated until popped for reaping.
        unsafe {
            assert!(!t.is_null() && !(*t).queued && (*t).next.is_null() && (*t).prev.is_null());
            (*t).queued = true;
            (*t).prev = self.tail;
            if self.tail.is_null() {
                self.head = t;
            } else {
                (*self.tail).next = t;
            }
            self.tail = t;
        }
    }
    pub fn pop(&mut self) -> Option<*mut Task> {
        let t = self.head;
        if t.is_null() {
            return None;
        }
        // SAFETY: the queue owns these links and interrupts are masked.
        unsafe {
            self.head = (*t).next;
            if self.head.is_null() {
                self.tail = null_mut();
            } else {
                (*self.head).prev = null_mut();
            }
            (*t).next = null_mut();
            assert!((*t).queued);
            (*t).queued = false;
        }
        Some(t)
    }
    pub fn empty(&self) -> bool {
        assert_eq!(self.head.is_null(), self.tail.is_null());
        self.head.is_null()
    }
}
struct Scheduler {
    ready: Queue,
    sleep: Queue,
    dead: Queue,
    current: *mut Task,
    now: u32,
    start: u32,
    switches: u64,
    wakes: u64,
    idles: u64,
    reaped: u64,
}
static mut S: Scheduler = Scheduler {
    ready: Queue::new(),
    sleep: Queue::new(),
    dead: Queue::new(),
    current: null_mut(),
    now: 0,
    start: 0,
    switches: 0,
    wakes: 0,
    idles: 0,
    reaped: 0,
};

fn with<R>(f: impl FnOnce(&mut Scheduler) -> R) -> R {
    // SAFETY: single CPU. Callbacks never re-enter or suspend the scheduler.
    platform::critical(|| unsafe { f(&mut *(&raw mut S)) })
}
pub fn scheduler_init() {
    with(|s| {
        s.current = task_get_kernel_task();
        s.now = crate::time::ticks() as u32;
    });
}
pub fn begin_measurement() {
    with(|s| {
        s.start = s.now;
        s.switches = 0;
        s.wakes = 0;
        s.idles = 0;
        s.reaped = 0;
    });
}
pub fn counters() -> (u32, u64, u64, u64) {
    with(|s| (s.now.wrapping_sub(s.start), s.switches, s.wakes, s.idles))
}
pub fn scheduler_get_current_task() -> *mut Task {
    with(|s| s.current)
}
pub fn scheduler_add_task(t: *mut Task) {
    assert!(!t.is_null() && t != task_get_kernel_task());
    // SAFETY: creator hands off a new task before IRQ enable.
    with(|s| unsafe {
        assert!((*t).state == State::Ready);
        s.ready.push(t);
    });
}
pub fn reaped() -> u64 {
    with(|s| s.reaped)
}

pub fn reap_previous() {
    // A switch can retire at most one task. The next trap (or idle
    // continuation) runs on another stack, after IRET/ERET has completed.
    if let Some(t) = with(|s| s.dead.pop()) {
        task_destroy(t);
        with(|s| s.reaped += 1);
    }
}

pub fn scheduler_block_current_task() {
    // SAFETY: wait queue registration and transition occur with IRQs masked.
    with(|s| unsafe {
        assert!(s.current != task_get_kernel_task() && (*s.current).state == State::Running);
        assert!((*s.current).queued && !(*s.current).sleeping);
        (*s.current).state = State::Blocked;
        (*s.current).left = 0;
    });
}
pub fn scheduler_unblock_task(t: *mut Task) {
    // SAFETY: caller just detached this live waiter. Only Blocked can become Ready.
    with(|s| unsafe {
        assert!((*t).state == State::Blocked && !(*t).sleeping && !(*t).queued);
        (*t).state = State::Ready;
        s.ready.push(t);
        s.wakes += 1;
    });
}
pub fn scheduler_sleep_current_task(ticks: u32) {
    assert!(ticks <= crate::time::MAX_SLEEP);
    platform::critical(|| {
        // SAFETY: running non-idle task, not linked in any queue.
        with(|s| unsafe {
            let t = s.current;
            assert_ne!(t, task_get_kernel_task());
            assert!((*t).state == State::Running && !(*t).queued);
            (*t).left = 0;
            if ticks != 0 {
                (*t).deadline = s.now.wrapping_add(ticks);
                (*t).sleeping = true;
                (*t).state = State::Blocked;
                s.sleep.push(t);
            }
        });
        crate::traps::switch();
    });
}

pub fn schedule(frame: usize, tick: Option<u32>) -> usize {
    reap_previous();
    // SAFETY: both entry paths mask IRQs. No task is freed during switching;
    // the returned context belongs to a live task or the static idle task.
    with(|s| unsafe {
        let elapsed = tick.map_or(0, |now| now.wrapping_sub(s.now));
        if let Some(now) = tick {
            s.now = now;
            let mut pending = Queue::new();
            while let Some(t) = s.sleep.pop() {
                assert!((*t).state == State::Blocked && (*t).sleeping);
                if crate::time::due(now, (*t).deadline) {
                    (*t).sleeping = false;
                    (*t).state = State::Ready;
                    s.ready.push(t);
                    s.wakes += 1;
                } else {
                    pending.push(t);
                }
            }
            s.sleep = pending;
        }
        let old = s.current;
        let idle = task_get_kernel_task();
        assert_eq!((*idle).state == State::Running, old == idle);
        assert!(!(*idle).queued);
        if tick.is_some() && old != idle && (*old).left > elapsed {
            (*old).left -= elapsed;
            return frame;
        }
        (*old).context = frame;
        match (*old).state {
            State::Running => {
                (*old).state = State::Ready;
                if old != idle {
                    s.ready.push(old);
                }
            }
            State::Dead => {
                assert!(s.dead.head.is_null() && old != idle);
                s.dead.push(old);
            }
            State::Blocked => assert!((*old).queued),
            State::Ready => unreachable!("current task already queued"),
        }
        let next = s.ready.pop().unwrap_or(idle);
        assert!((*next).state == State::Ready && !(*next).queued && !(*next).sleeping);
        if old != next {
            s.switches += 1;
            if next == idle {
                s.idles += 1;
            }
        }
        (*next).state = State::Running;
        (*next).left = QUANTUM;
        s.current = next;
        (*next).context
    })
}

static TURN: AtomicU32 = AtomicU32::new(0);
fn spin(id: u32) {
    for round in 0..4 {
        let expected = round * 2 + id;
        #[cfg(target_arch = "aarch64")]
        platform::wait_turn(&TURN, expected);
        #[cfg(not(target_arch = "aarch64"))]
        while TURN.load(SeqCst) != expected {
            core::hint::spin_loop();
        }
        TURN.store(expected + 1, SeqCst);
    }
    if id == 1 {
        write("Preempt OK\n");
    }
}
fn first() {
    spin(0);
}
fn second() {
    spin(1);
}
pub fn preemption_test() {
    for entry in [first as Entry, second] {
        scheduler_add_task(create(b"cpu", entry, 1, STACK));
    }
}
