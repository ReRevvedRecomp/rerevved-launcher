use crate::error::{Error, Result};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static BUSY: AtomicBool = AtomicBool::new(false);

/// Held for the whole of a network check, a launch or a script start, so the
/// probe never overlaps a game or server start the launcher is making.
#[derive(Debug)]
pub struct Busy(());

impl Busy {
    pub fn acquire() -> Result<Busy> {
        if BUSY
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            Ok(Busy(()))
        } else {
            Err(Error::new(
                "The launcher is busy with another task. Wait for it to finish, then try again.",
            ))
        }
    }
}

impl Busy {
    /// Waits out a short background task such as the startup update check, then
    /// refuses like `acquire`.
    pub fn acquire_waiting(limit: Duration) -> Result<Busy> {
        let deadline = Instant::now() + limit;
        loop {
            match Busy::acquire() {
                Ok(busy) => return Ok(busy),
                Err(e) if Instant::now() >= deadline => return Err(e),
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    // Both tests share one flag for the whole process, so they must not run at once.
    static SERIAL: Mutex<()> = Mutex::new(());

    #[test]
    fn a_second_holder_is_refused_until_the_first_drops() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let first = Busy::acquire().unwrap();
        assert!(Busy::acquire().is_err());
        drop(first);
        let again = Busy::acquire().unwrap();
        drop(again);
    }

    #[test]
    fn a_waiting_holder_gets_the_guard_once_it_is_released() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let first = Busy::acquire().unwrap();
        let waiter = std::thread::spawn(|| Busy::acquire_waiting(Duration::from_secs(5)).is_ok());
        std::thread::sleep(Duration::from_millis(300));
        drop(first);
        assert!(waiter.join().unwrap());
        let held = Busy::acquire().unwrap();
        assert!(Busy::acquire_waiting(Duration::from_millis(200)).is_err());
        drop(held);
    }
}
