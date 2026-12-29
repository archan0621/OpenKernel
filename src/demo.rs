use crate::{
    channel::*,
    console::{Output, write},
    platform,
    scheduler::*,
    task::*,
};
use core::fmt::Write;

static REQUEST: Channel = Channel::new();

fn self_yield() {
    assert!(!platform::irq_masked());
    let current = task_get_current();
    platform::critical(|| {
        let ticks = crate::time::ticks();
        let mut last = crate::clock::now().unwrap();
        let stats = counters();
        for _ in 0..64 {
            platform::critical(|| {
                task_sleep_ticks(0);
                let now = crate::clock::now().unwrap();
                assert!(now >= last);
                last = now;
                assert!(platform::irq_masked());
            });
            assert!(platform::irq_masked());
            assert_eq!(task_get_current(), current);
        }
        assert_eq!(crate::time::ticks(), ticks);
        assert_eq!(stats, counters());
    });
    assert!(!platform::irq_masked());
    write("Solo yield OK\n");
}

fn reclamation_stress() {
    use crate::heap::kmalloc_used_bytes;
    use core::sync::atomic::{AtomicU32, Ordering::SeqCst};
    static FINISHED: AtomicU32 = AtomicU32::new(0);
    static HEART: AtomicU32 = AtomicU32::new(0);
    static STOP: AtomicU32 = AtomicU32::new(0);
    fn busy() {
        let guard = [0x55aa55aa_u32; 32];
        while STOP.load(SeqCst) == 0 {
            HEART.fetch_add(1, SeqCst);
            core::hint::spin_loop();
        }
        assert_eq!(core::hint::black_box(&guard), &[0x55aa55aa; 32]);
    }
    fn short() {
        assert!(FINISHED.fetch_add(1, SeqCst) < 32);
    }
    fn controller() {
        let idle = counters().3;
        let live = kmalloc_used_bytes();
        let mut peak = live;
        let mut previous = 0;
        for batch in 1..=4 {
            for _ in 0..8 {
                let t = create(b"short", short, 1, STACK);
                if t.is_null() {
                    let _ = writeln!(
                        Output,
                        "Reclaim allocation failed finished={} used={}",
                        FINISHED.load(SeqCst),
                        kmalloc_used_bytes()
                    );
                    panic!("retained stacks");
                }
                scheduler_add_task(t);
            }
            peak = peak.max(kmalloc_used_bytes());
            while FINISHED.load(SeqCst) < batch * 8 || HEART.load(SeqCst) == previous {
                task_yield();
            }
            previous = HEART.load(SeqCst);
            assert_eq!(idle, counters().3);
        }
        task_yield();
        assert_eq!(idle, counters().3);
        assert_eq!(kmalloc_used_bytes(), live);
        let _ = writeln!(Output, "Reclaim live={live} peak={peak} idle_delta=0");
        STOP.store(1, SeqCst);
    }
    let before = kmalloc_used_bytes();
    for entry in [controller as Entry, busy] {
        scheduler_add_task(create(b"load", entry, 1, STACK));
    }
    crate::traps::switch();
    reap_previous();
    assert_eq!(reaped(), 34);
    assert_eq!(FINISHED.load(SeqCst), 32);
    assert_eq!(kmalloc_used_bytes(), before);
    let _ = writeln!(
        Output,
        "Reclaim 32 OK before={before} after={}",
        kmalloc_used_bytes()
    );
}

fn stress() {
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static DONE: AtomicU32 = AtomicU32::new(0);
    static PING: Channel = Channel::new();
    static PONG: Channel = Channel::new();
    fn requester() {
        for value in 1..=256 {
            let before = crate::clock::now().unwrap();
            PING.send(Message {
                value,
                ..Message::default()
            });
            assert_eq!(PONG.recv().0.value, value);
            task_yield();
            assert!(crate::clock::now().unwrap() >= before);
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
    let start = crate::clock::now().unwrap();
    crate::traps::switch();
    assert_eq!(DONE.load(Relaxed), 2);
    let elapsed = crate::clock::now().unwrap().0 - start.0;
    assert!(elapsed < 2_560_000_000);
    let switches = counters().1;
    assert!(switches >= 512);
    reap_previous();
    assert_eq!(crate::heap::kmalloc_used_bytes(), before);
    let _ = writeln!(
        Output,
        "Immediate handoff OK switches={switches} elapsed_ns={elapsed}"
    );
}

fn channel_stress() {
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static PIPE: Channel = Channel::new();
    // Consumers may be preempted after dequeue. Record by dequeue sequence
    // and check each producer's order only once both consumers have exited.
    static RECEIVED: [AtomicU32; 1024] = [const { AtomicU32::new(0) }; 1024];
    fn send(sender: u32) {
        for value in 1..=512 {
            PIPE.send(Message {
                kind: 7,
                sender,
                value,
            });
        }
    }
    fn receive() {
        for _ in 0..512 {
            let (m, seq) = PIPE.recv();
            assert!(m.kind == 7 && m.sender < 2 && (1..=512).contains(&m.value));
            let record = m.sender * 1024 + m.value;
            assert_eq!(RECEIVED[seq as usize - 1].swap(record, Relaxed), 0);
        }
    }
    let before = crate::heap::kmalloc_used_bytes();
    begin_measurement();
    for entry in [receive as Entry, receive, || send(0), || send(1)] {
        scheduler_add_task(create(b"ipc", entry, 1, STACK));
    }
    crate::traps::switch();
    reap_previous();
    assert_eq!(reaped(), 4);
    assert_eq!(crate::heap::kmalloc_used_bytes(), before);
    assert!(PIPE.drained());
    let mut counts = [0u32; 2];
    for slot in &RECEIVED {
        let record = slot.load(Relaxed);
        let count = &mut counts[(record / 1024) as usize];
        *count += 1;
        assert_eq!(record % 1024, *count);
    }
    assert_eq!(counts, [512, 512]);
    let [send, recv] = PIPE.wake_counts();
    assert!(send > 1 && recv > 1);
    let _ = writeln!(Output, "IPC 1024 OK sender={send} receiver={recv}");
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
                let _ = writeln!(Output, "\nREAPED count={}", reaped());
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
        let before = crate::clock::now();
        task_sleep_ticks(50);
        if let Some(start) = before {
            assert!(crate::clock::now().unwrap() > start);
        }
    }
}

pub fn demo_start(test: u32) {
    check();
    if test != 0 {
        let start = crate::clock::now().unwrap();
        let ticks = crate::time::ticks();
        scheduler_add_task(create(b"solo", self_yield, 1, STACK));
        crate::traps::switch();
        reap_previous();
        assert_eq!(reaped(), 1);
        begin_measurement();
        stress();
        begin_measurement();
        reclamation_stress();
        let events = crate::time::ticks() - ticks;
        let ns = crate::clock::now().unwrap().0 - start.0;
        assert!(events > 0 && ns > 0);
        let _ = writeln!(
            Output,
            "PROGRESS ns={ns} irqs={events} control_ms={}",
            crate::time::millis(events)
        );
        channel_stress();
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
