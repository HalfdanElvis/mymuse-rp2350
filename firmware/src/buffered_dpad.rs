use core::cell::RefCell;

use critical_section::Mutex;
use mymuse_core::app::InputAction;

use super::stubs::DpadState;

const QUEUE_SIZE: usize = 32;
type Event = (InputAction, u64);

struct Sampler {
    buttons: DpadState,
    events: [Option<Event>; QUEUE_SIZE],
    head: usize,
    count: usize,
}

static SAMPLER: Mutex<RefCell<Option<Sampler>>> = Mutex::new(RefCell::new(None));

pub fn start() -> Result<(), ()> {
    critical_section::with(|cs| {
        SAMPLER.borrow(cs).replace(Some(Sampler {
            buttons: DpadState::default(),
            events: [None; QUEUE_SIZE],
            head: 0,
            count: 0,
        }));
    });
    unsafe extern "C" {
        fn mymuse_dpad_start() -> bool;
    }
    unsafe { mymuse_dpad_start() }.then_some(()).ok_or(())
}

pub fn pop() -> Option<Event> {
    critical_section::with(|cs| {
        let mut slot = SAMPLER.borrow(cs).borrow_mut();
        let sampler = slot.as_mut()?;
        let event = sampler.events[sampler.head].take()?;
        sampler.head = (sampler.head + 1) % QUEUE_SIZE;
        sampler.count -= 1;
        Some(event)
    })
}

#[unsafe(no_mangle)]
extern "C" fn mymuse_dpad_sample(pressed: u32, now_ms: u64) {
    critical_section::with(|cs| {
        let mut slot = SAMPLER.borrow(cs).borrow_mut();
        let Some(sampler) = slot.as_mut() else { return };
        sampler.buttons.sample(
            core::array::from_fn(|index| pressed & (1 << index) != 0),
            now_ms,
        );
        while let Some(action) = sampler.buttons.pop() {
            if sampler.count == QUEUE_SIZE {
                // Keep the newest edges, including releases, after a long stall.
                sampler.head = (sampler.head + 1) % QUEUE_SIZE;
                sampler.count -= 1;
            }
            let tail = (sampler.head + sampler.count) % QUEUE_SIZE;
            sampler.events[tail] = Some((action, now_ms));
            sampler.count += 1;
        }
    });
}
