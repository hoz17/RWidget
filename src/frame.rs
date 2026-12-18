//! One deadline for all fast widgets. The UI thread sleeps until input or the
//! next frame. A late wake-up does not add permanent drift to the animation.
use std::{
    ptr::null,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, WAIT_FAILED},
    System::Threading::{
        CreateWaitableTimerExW, SetWaitableTimer, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
        TIMER_ALL_ACCESS,
    },
    UI::WindowsAndMessaging::{MsgWaitForMultipleObjectsEx, MWMO_INPUTAVAILABLE, QS_ALLINPUT},
};

pub const FAST_MS: u32 = 16;
const PERIOD: Duration = Duration::from_nanos(16_666_667);

pub struct Clock {
    timer: HANDLE,
    next: Option<Instant>,
}

fn advance(deadline: Instant, now: Instant) -> Instant {
    let next = deadline + PERIOD;
    if next <= now {
        now + PERIOD
    } else {
        next
    }
}

impl Clock {
    pub fn new() -> Self {
        // Fall back to a timed message wait on versions without high-res timers.
        let timer = unsafe {
            CreateWaitableTimerExW(
                null(),
                null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            )
        };
        Self { timer, next: None }
    }
    pub fn reset(&mut self) {
        self.next = None;
    }
    pub fn wait(&mut self) -> bool {
        let now = Instant::now();
        let deadline = *self.next.get_or_insert(now + PERIOD);
        if now < deadline {
            let delay = deadline - now;
            // Windows relative due times are negative, in 100 ns units.
            let due = -(delay.as_nanos().div_ceil(100) as i64);
            unsafe {
                let armed = !self.timer.is_null()
                    && SetWaitableTimer(self.timer, &due, 0, None, null(), 0) != 0;
                if !armed
                    || MsgWaitForMultipleObjectsEx(
                        1,
                        &self.timer,
                        u32::MAX,
                        QS_ALLINPUT,
                        MWMO_INPUTAVAILABLE,
                    ) == WAIT_FAILED
                {
                    let timeout = deadline
                        .saturating_duration_since(Instant::now())
                        .as_nanos()
                        .div_ceil(1_000_000) as u32;
                    if MsgWaitForMultipleObjectsEx(
                        0,
                        null(),
                        timeout,
                        QS_ALLINPUT,
                        MWMO_INPUTAVAILABLE,
                    ) == WAIT_FAILED
                    {
                        std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
                    }
                }
            }
        }
        let now = Instant::now();
        if now < deadline {
            return false;
        }
        self.next = Some(advance(deadline, now));
        true
    }
}

impl Drop for Clock {
    fn drop(&mut self) {
        if !self.timer.is_null() {
            unsafe {
                CloseHandle(self.timer);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corrects_jitter_without_burst_after_a_stall() {
        let start = Instant::now();
        let mut due = start;
        for _ in 0..60 {
            due = advance(due, due + Duration::from_millis(2));
        }
        assert_eq!(due - start, PERIOD * 60);
        let resume = due + Duration::from_secs(2);
        assert_eq!(advance(due, resume), resume + PERIOD);
    }
}
