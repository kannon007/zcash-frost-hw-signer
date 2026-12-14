//! 5-Way Tactile Navigation Button Debouncer (PE7, PE8, PE9, PE11, PE12 — unique EXTI lines).

use embassy_futures::select::{select5, Either5};
use embassy_stm32::exti::ExtiInput;
use embassy_stm32::mode::Async;
use embassy_time::{Duration, Instant, Timer};

const DEBOUNCE_MS: u64 = 25;
const LONG_PRESS_MS: u64 = 800;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavEvent {
    Up,
    Down,
    Left,
    Right,
    OkShort,
    OkLongCancel,
}

pub struct NavButtons<'d> {
    up: ExtiInput<'d, Async>,
    down: ExtiInput<'d, Async>,
    left: ExtiInput<'d, Async>,
    right: ExtiInput<'d, Async>,
    ok: ExtiInput<'d, Async>,
}

impl<'d> NavButtons<'d> {
    pub fn new(
        up: ExtiInput<'d, Async>,
        down: ExtiInput<'d, Async>,
        left: ExtiInput<'d, Async>,
        right: ExtiInput<'d, Async>,
        ok: ExtiInput<'d, Async>,
    ) -> Self {
        Self {
            up,
            down,
            left,
            right,
            ok,
        }
    }

    /// Asynchronously wait for the next debounced 5-way navigation button press.
    pub async fn next_event(&mut self) -> NavEvent {
        loop {
            let ev = select5(
                self.up.wait_for_falling_edge(),
                self.down.wait_for_falling_edge(),
                self.left.wait_for_falling_edge(),
                self.right.wait_for_falling_edge(),
                self.ok.wait_for_falling_edge(),
            )
            .await;

            Timer::after(Duration::from_millis(DEBOUNCE_MS)).await;

            match ev {
                Either5::First(()) if self.up.is_low() => return NavEvent::Up,
                Either5::Second(()) if self.down.is_low() => return NavEvent::Down,
                Either5::Third(()) if self.left.is_low() => return NavEvent::Left,
                Either5::Fourth(()) if self.right.is_low() => return NavEvent::Right,
                Either5::Fifth(()) if self.ok.is_low() => {
                    let pressed_at = Instant::now();
                    while self.ok.is_low() {
                        if pressed_at.elapsed() >= Duration::from_millis(LONG_PRESS_MS) {
                            return NavEvent::OkLongCancel;
                        }
                        Timer::after(Duration::from_millis(20)).await;
                    }
                    return NavEvent::OkShort;
                }
                _ => continue, // Contact bounce filtered out
            }
        }
    }
}
