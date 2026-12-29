const CAP: usize = 16;
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Message {
    pub kind: u32,
    pub sender: u32,
    pub value: u32,
}

#[derive(Default)]
struct Ring {
    buf: [Message; CAP],
    head: usize,
    len: usize,
}
impl Ring {
    fn send(&mut self, m: Message) -> bool {
        if self.len == CAP {
            return false;
        }
        self.buf[(self.head + self.len) % CAP] = m;
        self.len += 1;
        true
    }
    fn recv(&mut self) -> Option<Message> {
        if self.len == 0 {
            return None;
        }
        let m = self.buf[self.head];
        self.head = (self.head + 1) % CAP;
        self.len -= 1;
        Some(m)
    }
}

pub fn check() {
    let mut ring = Ring::default();
    assert_eq!(ring.recv(), None);
    let msg = |value| Message {
        value,
        ..Message::default()
    };
    for i in 0..16 {
        assert!(ring.send(msg(i)));
    }
    assert!(!ring.send(msg(99)));
    for i in 0..8 {
        assert_eq!(ring.recv(), Some(msg(i)));
    }
    for i in 16..24 {
        assert!(ring.send(msg(i)));
    }
    for i in 8..24 {
        assert_eq!(ring.recv(), Some(msg(i)));
    }
    assert_eq!(ring.recv(), None);
}

#[test]
fn wraparound() {
    check();
}

#[cfg(not(test))]
mod runtime {
    use super::*;
    use crate::{platform, scheduler::*, task::task_get_current};
    use core::cell::UnsafeCell;
    struct State {
        sequence: u32,
        wakes: [u32; 2],
        ring: Ring,
        senders: Queue,
        receivers: Queue,
    }
    pub struct Channel(UnsafeCell<State>);
    // SAFETY: single CPU; all accesses below mask IRQs and references
    // expire before waiting. There are no user callbacks in the critical section.
    unsafe impl Sync for Channel {}
    impl Channel {
        pub const fn new() -> Self {
            Self(UnsafeCell::new(State {
                sequence: 0,
                wakes: [0; 2],
                ring: Ring {
                    buf: [Message {
                        kind: 0,
                        sender: 0,
                        value: 0,
                    }; CAP],
                    head: 0,
                    len: 0,
                },
                senders: Queue::new(),
                receivers: Queue::new(),
            }))
        }

        fn transfer(&self, input: Option<Message>, wait: bool) -> Option<(Message, u32)> {
            loop {
                let result = platform::critical(|| {
                    // SAFETY: exclusive until IRQ restoration; never held across idle.
                    let s = unsafe { &mut *self.0.get() };
                    let (result, blocked, wake) = if let Some(m) = input {
                        (
                            s.ring.send(m).then_some(m),
                            &mut s.senders,
                            &mut s.receivers,
                        )
                    } else {
                        (s.ring.recv(), &mut s.receivers, &mut s.senders)
                    };
                    if result.is_some() {
                        if let Some(t) = wake.pop() {
                            scheduler_unblock_task(t);
                            let i = usize::from(input.is_some());
                            s.wakes[i] = s.wakes[i].saturating_add(1);
                        }
                    } else if wait {
                        blocked.push(task_get_current());
                        scheduler_block_current_task();
                    }
                    let output = result.map(|m| {
                        if input.is_none() {
                            s.sequence = s.sequence.wrapping_add(1);
                        }
                        (m, s.sequence)
                    });
                    // The channel borrow ends before switching. Keep IRQs masked
                    // until the scheduler has saved the waiter's frame.
                    if wait && output.is_none() {
                        crate::traps::switch();
                    }
                    output
                });
                if result.is_some() || !wait {
                    return result;
                }
            }
        }
        pub fn try_send(&self, m: Message) -> bool {
            self.transfer(Some(m), false).is_some()
        }
        pub fn wake_counts(&self) -> [u32; 2] {
            // SAFETY: the IRQ mask excludes concurrent channel transitions.
            platform::critical(|| unsafe { (*self.0.get()).wakes })
        }
        pub fn drained(&self) -> bool {
            // SAFETY: local IRQs exclude changes to all three queues.
            platform::critical(|| unsafe {
                let state = &*self.0.get();
                state.ring.len == 0 && state.senders.empty() && state.receivers.empty()
            })
        }
        pub fn send(&self, m: Message) {
            self.transfer(Some(m), true);
        }
        pub fn try_recv(&self) -> Option<(Message, u32)> {
            self.transfer(None, false)
        }
        pub fn recv(&self) -> (Message, u32) {
            self.transfer(None, true).unwrap()
        }
    }
}
#[cfg(not(test))]
pub use runtime::*;
