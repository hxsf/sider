//! Desktop adapter for the existing Session and Events entry points.
use crate::wake::Wake;

impl From<cpui::Waker> for Wake {
    fn from(waker: cpui::Waker) -> Self {
        Self(waker.into_callback())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, mpsc};

    #[test]
    fn desktop_wake_reuses_the_callback_and_only_notifies_when_called() {
        let (tx, rx) = mpsc::channel();
        let desktop = cpui::Waker::new(move || tx.send(()).unwrap());
        let wake = Wake::from(desktop.clone());
        let worker = wake.clone();
        assert!(Arc::ptr_eq(&worker.0, &desktop.into_callback()));
        assert!(rx.try_recv().is_err());
        std::thread::spawn(move || worker.wake()).join().unwrap();
        wake.wake();
        assert_eq!(rx.try_iter().count(), 2);
    }
}
