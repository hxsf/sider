//! Only a deliberate application quit waits for a visible result. Do not
//! carry an editor, receipt payload, database or native handle into the wait.
use super::*;
use crate::storage::{EXIT_GRACE, Error, Port};
use std::sync::mpsc::{self, Receiver, TryRecvError};

const WARNING: Duration = Duration::from_millis(2800);

#[derive(Default)]
pub(super) enum Closing {
    #[default]
    New,
    Waiting(Receiver<Phase>),
    Ended,
}
pub(super) enum Phase {
    Warn(mpsc::Sender<()>),
    Done,
}

fn watch(
    finished: Receiver<Result<(), Error>>,
    wake: Wake,
    grace: Duration,
    warning: Duration,
) -> Closing {
    let pending = match finished.try_recv() {
        Ok(Ok(())) => return Closing::Ended,
        Ok(Err(_)) | Err(TryRecvError::Disconnected) => false,
        Err(TryRecvError::Empty) => true,
    };
    let (send, receive) = mpsc::channel();
    // A single short-lived waiter on exit, independent of the clipboard
    // queues. A disconnected sender or a timeout cannot confirm a commit.
    let waiting = std::thread::Builder::new()
        .name("clip-exit".into())
        .spawn(move || {
            if !pending || !matches!(finished.recv_timeout(grace), Ok(Ok(()))) {
                let (displayed, ack) = mpsc::channel();
                if send.send(Phase::Warn(displayed)).is_err() {
                    return;
                }
                wake.wake();
                // Start the lifetime when the desktop actually handled the
                // request. Abandon it immediately if the desktop goes away.
                if ack.recv_timeout(EXIT_GRACE).is_ok() {
                    std::thread::sleep(warning);
                }
            }
            let _ = send.send(Phase::Done);
            wake.wake();
        });
    if waiting.is_err() {
        eprintln!("Cliploom: history exit status unavailable");
        return Closing::Ended;
    }
    Closing::Waiting(receive)
}

impl<H: Host> Session<H> {
    /// Called by the shell after stop() has retired input. No polling loop,
    /// blocking platform checks, reopening of the shelf or active retry.
    pub fn settle_exit(&mut self) -> bool {
        if !self.quit {
            return false;
        }
        if matches!(self.closing, Closing::New) {
            let receipt = self.local.worker.as_mut().and_then(Port::take_close);
            self.closing = match receipt {
                None => Closing::Ended,
                Some(rx) => watch(rx, self.workers.signals.wake.clone(), EXIT_GRACE, WARNING),
            };
        }
        if let Closing::Waiting(rx) = &self.closing {
            match rx.try_recv() {
                Ok(Phase::Warn(displayed)) => {
                    if !self.locked
                        && let Some(host) = self.host.as_mut()
                    {
                        host.show_notice(Notice::HistoryUnconfirmed);
                        let _ = displayed.send(());
                    }
                    // The platform may have coalesced both wakeups already.
                    self.wake();
                    return false;
                }
                Err(TryRecvError::Empty) => return false,
                Ok(Phase::Done) | Err(TryRecvError::Disconnected) => {
                    self.closing = Closing::Ended;
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_missing_or_overdue_receipts_emit_one_warning_then_finish() {
        for mode in ["failure", "disconnected", "timeout"] {
            let (exit, rx) = mpsc::channel();
            let (signal, wakes) = mpsc::channel();
            match mode {
                // Keep the sender alive after a failure: waiting for a
                // second response here would extend the exit deadline.
                "failure" => exit.send(Err(Error::Io)).unwrap(),
                "disconnected" => drop(exit),
                _ => (),
            }
            let wake = Wake::new(move || signal.send(()).unwrap());
            let grace = if mode == "timeout" {
                Duration::ZERO
            } else {
                EXIT_GRACE
            };
            let Closing::Waiting(progress) = watch(rx, wake, grace, Duration::ZERO) else {
                panic!("missing status")
            };
            wakes.recv_timeout(Duration::from_secs(2)).unwrap();
            let Ok(Phase::Warn(displayed)) = progress.try_recv() else {
                panic!("missing warning");
            };
            assert!(matches!(progress.try_recv(), Err(TryRecvError::Empty)));
            displayed.send(()).unwrap();
            wakes.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(matches!(progress.try_recv(), Ok(Phase::Done)));
            assert!(progress.try_recv().is_err());
        }
    }

    #[test]
    fn confirmed_finish_before_or_after_the_first_poll_has_no_warning() {
        for ready in [true, false] {
            let (exit, rx) = mpsc::channel();
            if ready {
                exit.send(Ok(())).unwrap();
            }
            let wake = Wake::new(|| {});
            let closing = watch(rx, wake, EXIT_GRACE, Duration::ZERO);
            if ready {
                assert!(matches!(closing, Closing::Ended));
            } else {
                let Closing::Waiting(progress) = closing else {
                    panic!("did not wait")
                };
                assert!(progress.try_recv().is_err());
                exit.send(Ok(())).unwrap();
                assert!(matches!(
                    progress.recv_timeout(Duration::from_secs(2)),
                    Ok(Phase::Done)
                ));
            }
        }
    }
}
