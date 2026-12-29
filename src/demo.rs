use crate::{
    channel::*,
    console::{Output, write},
    platform,
    scheduler::*,
    task::*,
};
use core::fmt::Write;

static REQUEST: Channel = Channel::new();

fn stress() {
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static DONE: AtomicU32 = AtomicU32::new(0);
    static PING: Channel = Channel::new();
    static PONG: Channel = Channel::new();
    fn requester() {
        for value in 1..=256 {
            PING.send(Message {
                value,
                ..Message::default()
            });
            assert_eq!(PONG.recv().0.value, value);
            task_yield();
        }
        DONE.fetch_add(1, Relaxed);
    }
    fn responder() {
        for value in 1..=256 {
            let (message, sequence) = PING.recv();
            assert_eq!((message.value, sequence), (value, value));
            PONG.send(message);
            task_yield();
        }
        DONE.fetch_add(1, Relaxed);
    }
    let before = crate::heap::kmalloc_used_bytes();
    for entry in [requester as Entry, responder] {
        scheduler_add_task(create(b"stress", entry, 1, STACK));
    }
    let start = crate::time::elapsed();
    crate::traps::switch();
    assert_eq!(DONE.load(Relaxed), 2);
    assert!(crate::time::elapsed() - start < 2560);
    let switches = counters().1;
    assert!(switches >= 512);
    scheduler_reap_terminated_tasks();
    assert_eq!(crate::heap::kmalloc_used_bytes(), before);
    let _ = writeln!(
        Output,
        "Immediate handoff OK switches={switches} elapsed_ms={}",
        crate::time::elapsed() - start
    );
}

fn producer() {
    let mut value = 0u32;
    // SAFETY: PID never changes over the current task lifetime.
    let sender = unsafe { (*task_get_current()).pid };
    loop {
        for _ in 0..20 {
            value = value.wrapping_add(1);
            let m = Message {
                kind: 1,
                sender,
                value,
            };
            if !REQUEST.try_send(m) {
                write("F");
                REQUEST.send(m);
            }
            write("S");
        }
        task_sleep_ticks(80);
    }
}
fn consume(label: char) {
    loop {
        let (m, sequence) = REQUEST.try_recv().unwrap_or_else(|| {
            write("E");
            REQUEST.recv()
        });
        assert_eq!(m.value, sequence);
        if sequence == 40 {
            platform::critical(|| {
                let (ticks, switches, wakes, idles) = counters();
                let [send, recv] = REQUEST.wake_counts();
                let _ = writeln!(
                    Output,
                    "\nSTATS ticks={ticks} switches={switches} wakes={wakes} idles={idles} sender={send} receiver={recv}"
                );
                write("FIFO 40 OK\n");
            });
        }
        assert_eq!(m.kind, 1);
        assert_ne!(m.sender, 0);
        let _ = write!(Output, "{label}{}", m.value % 10);
        task_sleep_ticks(12);
    }
}
fn a() {
    consume('a');
}
fn b() {
    consume('b');
}
fn heartbeat() {
    loop {
        write(".");
        task_sleep_ticks(50);
    }
}

pub fn demo_start(test: u32) {
    check();
    if test != 0 {
        stress();
    }
    begin_measurement();
    for (label, func) in [
        ("consumerA", a as Entry),
        ("consumerB", b),
        ("producer", producer),
        ("heartbeat", heartbeat),
    ] {
        scheduler_add_task(create(label.as_bytes(), func, 1, STACK));
    }
    if test != 0 {
        scheduler_add_task(return_probe());
        preemption_test();
    }
    write("Queue OK\nDEMO\n");
    crate::traps::switch();
}
