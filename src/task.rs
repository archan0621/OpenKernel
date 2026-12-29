use crate::{console::write, heap::*, platform};
use core::{mem::size_of, ptr::null_mut};
pub type Entry = fn();
pub const STACK: usize = 16384;
pub const QUANTUM: u32 = 10;
const _: () = assert!(State::Blocked as u32 == 2 && State::Dead as u32 == 3);
#[repr(u32)]
#[derive(PartialEq, Clone, Copy)]
pub enum State {
    Running,
    Ready,
    Blocked,
    Dead,
}
#[repr(C)]
pub struct Task {
    pub pid: u32,
    name: [u8; 32],
    pub state: State,
    pub context: usize,
    stack: *mut u8,
    directory: usize,
    entry: Option<Entry>,
    priority: u32,
    quantum: u32,
    pub left: u32,
    pub deadline: u32,
    pub sleeping: bool,
    pub queued: bool,
    pub next: *mut Task,
    pub prev: *mut Task,
    created: u32,
    cpu: u32,
}

static mut IDLE: Task = Task {
    pid: 0,
    name: [0; 32],
    state: State::Running,
    context: 0,
    stack: null_mut(),
    directory: 0,
    entry: None,
    priority: 0,
    quantum: QUANTUM,
    left: QUANTUM,
    deadline: 0,
    sleeping: false,
    queued: false,
    next: null_mut(),
    prev: null_mut(),
    created: 0,
    cpu: 0,
};
static mut PID: u32 = 0;
use crate::scheduler::*;

pub fn task_get_kernel_task() -> *mut Task {
    &raw mut IDLE
}

pub fn task_get_current() -> *mut Task {
    scheduler_get_current_task()
}

pub fn task_init() {
    let before = kmalloc_used_bytes();
    assert!(create(b"failure", entry_probe, 1, usize::MAX).is_null());
    assert!(create(b"tiny", entry_probe, 1, STACK - 1).is_null());
    assert_eq!(before, kmalloc_used_bytes());
}

fn entry_probe() {
    task_yield();
    write("Task return OK\n");
}
pub fn return_probe() -> *mut Task {
    create(b"probe", entry_probe, 1, STACK)
}

pub fn create(name: &[u8], entry: Entry, priority: u32, size: usize) -> *mut Task {
    let t = kmalloc(size_of::<Task>()).cast::<Task>();
    if t.is_null() {
        return null_mut();
    }
    let stack = kmalloc(size);
    if stack.is_null() || size < STACK {
        kfree(stack);
        kfree(t.cast());
        return null_mut();
    }
    let mut label = [0; 32];
    let n = name.len().min(31);
    label[..n].copy_from_slice(&name[..n]);
    // SAFETY: single CPU serialized ID assignment.
    let pid = platform::critical(|| unsafe {
        PID += 1;
        PID
    });
    // SAFETY: fresh disjoint allocations, no publication until initialized.
    unsafe {
        let context = crate::traps::initial(stack.add(STACK), start);
        t.write(Task {
            pid,
            name: label,
            state: State::Ready,
            context,
            stack,
            directory: 0,
            entry: Some(entry),
            priority,
            quantum: QUANTUM,
            left: QUANTUM,
            deadline: 0,
            sleeping: false,
            queued: false,
            next: null_mut(),
            prev: null_mut(),
            created: 0,
            cpu: 0,
        });
    }
    t
}
extern "C" fn start() {
    // SAFETY: the scheduler selects the current non-idle task before IRQ return.
    let entry = unsafe { (*task_get_current()).entry.unwrap() };
    entry();
    task_exit();
}
fn task_exit() -> ! {
    let t = task_get_current();
    assert_ne!(t, task_get_kernel_task());
    // SAFETY: this task owns its state until the next timer switch.
    platform::critical(|| unsafe {
        (*t).state = State::Dead;
        (*t).left = 0;
        crate::traps::switch();
    });
    unreachable!("terminated task resumed")
}

pub fn task_destroy(t: *mut Task) {
    assert!(t != task_get_current() && t != task_get_kernel_task());
    // SAFETY: scheduler removed this terminated task from its final queue.
    unsafe {
        assert!((*t).state == State::Dead && !(*t).queued);
        assert!(kfree((*t).stack));
        assert!(kfree(t.cast()));
    }
}

pub fn task_sleep_ticks(n: u32) {
    scheduler_sleep_current_task(n);
}
pub fn task_yield() {
    task_sleep_ticks(0);
}
