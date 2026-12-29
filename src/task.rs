use crate::{console::write, heap::*, pc};
use core::{
    mem::{offset_of, size_of},
    ptr::null_mut,
};
pub type Entry = extern "C" fn();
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
    pub next: *mut Task,
    pub prev: *mut Task,
    created: u32,
    cpu: u32,
}
const _: () = assert!(
    size_of::<Task>() == 92 && offset_of!(Task, context) == 40 && offset_of!(Task, next) == 76
);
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
    next: null_mut(),
    prev: null_mut(),
    created: 0,
    cpu: 0,
};
static mut PID: u32 = 0;
unsafe extern "C" {
    fn scheduler_get_current_task() -> *mut Task;
    fn scheduler_unblock_task(t: *mut Task);
    fn scheduler_sleep_current_task(n: u32);
}

#[unsafe(no_mangle)]
pub extern "C" fn task_get_kernel_task() -> *mut Task {
    &raw mut IDLE
}

#[unsafe(no_mangle)]
pub extern "C" fn task_get_current() -> *mut Task {
    // SAFETY: C owns the current slot until the scheduler port.
    unsafe { scheduler_get_current_task() }
}

#[unsafe(no_mangle)]
extern "C" fn task_set_state(t: *mut Task, s: State) {
    // SAFETY: caller owns the new task before enqueue.
    unsafe {
        (*t).state = s;
    }
}

#[unsafe(no_mangle)]
extern "C" fn task_init() {
    let before = kmalloc_used_bytes();
    assert!(create(b"failure", entry_probe, 1, usize::MAX).is_null());
    assert_eq!(before, kmalloc_used_bytes());
}

extern "C" fn entry_probe() {
    write("Task return OK\n");
}
#[unsafe(no_mangle)]
extern "C" fn return_probe() -> *mut Task {
    create(b"probe", entry_probe, 1, STACK)
}

#[unsafe(no_mangle)]
extern "C" fn task_create(name: *const i8, entry: Entry, priority: u32) -> *mut Task {
    // SAFETY: C caller supplies a live NUL-terminated task name.
    let name = unsafe { core::ffi::CStr::from_ptr(name) };
    create(name.to_bytes(), entry, priority, STACK)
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
    let pid = pc::critical(|| unsafe {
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
#[unsafe(no_mangle)]
extern "C" fn task_exit() -> ! {
    let t = task_get_current();
    assert_ne!(t, task_get_kernel_task());
    // SAFETY: this task owns its state until the next timer switch.
    pc::critical(|| unsafe {
        (*t).state = State::Dead;
        (*t).left = 0;
    });
    loop {
        pc::cpu_idle();
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn task_destroy(t: *mut Task) {
    assert!(t != task_get_current() && t != task_get_kernel_task());
    // SAFETY: scheduler removed this terminated task from its final queue.
    unsafe {
        assert!((*t).state == State::Dead);
        assert!(kfree((*t).stack));
        assert!(kfree(t.cast()));
    }
    write("Reaped OK\n");
}

#[unsafe(no_mangle)]
extern "C" fn task_print_info(t: *mut Task) {
    // SAFETY: called before starting the scheduler with a live task.
    let name = unsafe { (*t).name };
    write(core::str::from_utf8(&name[..name.iter().position(|b| *b == 0).unwrap()]).unwrap_or("?"));
    write("\n");
}
#[unsafe(no_mangle)]
extern "C" fn task_unblock(t: *mut Task) {
    // SAFETY: C channel removed the waiter before handing it to the scheduler.
    unsafe {
        scheduler_unblock_task(t);
    }
}
#[unsafe(no_mangle)]
extern "C" fn task_sleep_ticks(n: u32) {
    // SAFETY: running task, scheduler initialized; zero means yield.
    unsafe {
        scheduler_sleep_current_task(n);
    }
    pc::cpu_idle();
}
#[unsafe(no_mangle)]
extern "C" fn task_yield() {
    task_sleep_ticks(0);
}
