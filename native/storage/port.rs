//! Session-side storage port. The owner receives commands in order and
//! returns numbered receipts. Only this side tracks outstanding budgets.
use super::{Command, Edit, Error, Read, Reply, read};
use crate::{
    platform::{Fault, Permit},
    runtime::budget::{self, Budget, Charge, Task},
    wake::QueueSignal,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender, SyncSender, TryRecvError},
    },
    thread,
    time::Duration,
};

pub(super) struct Job {
    pub(super) number: u64,
    pub(super) command: Command,
}
const MAX_PENDING: usize = 16;
const IN_FLIGHT: usize = 24 * 1024 * 1024;
// The OS may shut the event loop down without another update. A blocked
// provider must not leave Drop waiting forever. A timeout is never a receipt.
pub(crate) const EXIT_GRACE: Duration = Duration::from_secs(10);
pub(crate) struct Port {
    sender: Option<SyncSender<Job>>,
    replies: Receiver<Reply>,
    signal: QueueSignal,
    committed_inserts: Arc<AtomicU64>,
    finished: Option<Receiver<Result<(), Error>>>,
    closing: bool,
    count: usize,
    bytes: usize,
    number: u64,
    reads: std::collections::HashMap<u64, usize>,
    pub(crate) budget: Budget,
    charges: std::collections::HashMap<u64, Charge>,
}

impl Port {
    pub(super) fn spawn(
        signal: QueueSignal,
        run: impl FnOnce(Receiver<Job>, Sender<Reply>, Arc<AtomicU64>) -> Result<(), Error>
        + Send
        + 'static,
    ) -> Result<Self, Error> {
        // submit() caps ordinary and control jobs at MAX_PENDING + 8.
        // Keep the last slot for an ordered, nonblocking Finish.
        let (tx, rx) = mpsc::sync_channel::<Job>(MAX_PENDING + 8 + read::READ_PENDING + 1);
        let (done, replies) = mpsc::channel();
        let committed_inserts = Arc::new(AtomicU64::new(0));
        let commits = committed_inserts.clone();
        let (exit, finished) = mpsc::channel();
        thread::Builder::new()
            .name("clip-library".into())
            .spawn(move || {
                // run owns the database, advisory lock and job receiver.
                // Publish only after all three have been released.
                let result = run(rx, done, commits);
                let _ = exit.send(result);
            })?;
        Ok(Self {
            sender: Some(tx),
            replies,
            signal,
            committed_inserts,
            finished: Some(finished),
            closing: false,
            count: 0,
            bytes: 0,
            number: 0,
            reads: Default::default(),
            budget: Budget::default(),
            charges: Default::default(),
        })
    }

    /// Hold real receipts before receive() releases their queue budgets.
    /// Tests control delivery only. The sole writer still runs normally.
    #[cfg(test)]
    pub(crate) fn intercept_replies(&mut self) -> (Receiver<Reply>, Sender<Reply>) {
        let (send, receive) = mpsc::channel();
        (std::mem::replace(&mut self.replies, receive), send)
    }

    pub fn submit(&mut self, command: Command) -> Result<u64, Error> {
        if let Command::Read(read, valid) = command {
            return self.try_read(read, valid);
        }
        let size = if let Command::Edit(ref e) = command {
            e.size()
        } else {
            0
        };
        let control = matches!(
            command,
            Command::Edit(Edit::Configure(..) | Edit::PauseIfRecording | Edit::StopAll)
                | Command::Lock
                | Command::Unlock
        );
        let capture = matches!(command, Command::Edit(Edit::Capture { .. }));
        // Refuse a particular body on temporary queue pressure. A dead
        // owner or a failed transaction remains a library failure.
        let full = if capture || matches!(command, Command::Edit(Edit::SaveCopy { .. })) {
            Error::Refused(Fault::Busy)
        } else {
            Error::Overloaded
        };
        if self.count >= MAX_PENDING + if control { 8 } else { 0 } || self.bytes + size > IN_FLIGHT
        {
            return Err(full);
        }
        let charge = if control {
            None
        } else {
            let task = if capture { Task::Capture } else { Task::Edit };
            Some(self.budget.claim(task, size).ok_or(full)?)
        };
        self.number += 1;
        self.sender
            .as_ref()
            .ok_or(Error::Io)?
            .try_send(Job {
                number: self.number,
                command,
            })
            .map_err(|error| match error {
                mpsc::TrySendError::Full(_) => full,
                mpsc::TrySendError::Disconnected(_) => Error::Io,
            })?;
        self.bytes += size;
        self.count += 1;
        if let Some(charge) = charge {
            self.charges.insert(self.number, charge);
        }
        Ok(self.number)
    }
    pub fn try_read(&mut self, read: Read, valid: Permit) -> Result<u64, Error> {
        let cost = read.cost()?;
        if self.reads.len() >= read::READ_PENDING
            || self.reads.values().sum::<usize>() + cost > IN_FLIGHT
        {
            return Err(Error::Overloaded);
        }
        if !valid() {
            return Err(Error::Cancelled);
        }
        // The SQL result is copied to an owned Vec before becoming Arc bytes.
        // Reserve that transient copy before asking the owner for a body.
        let (kind, bytes) = match &read {
            Read::Thumbnail(_) => (Task::Thumbnail, cost * 2 + budget::THUMB),
            Read::Detail(row) if row.picture_meta().is_some() => (Task::Read, cost * 2),
            _ => (Task::Read, cost),
        };
        let charge = self.budget.claim(kind, bytes).ok_or(Error::Overloaded)?;
        self.number += 1;
        self.sender
            .as_ref()
            .ok_or(Error::Io)?
            .try_send(Job {
                number: self.number,
                command: Command::Read(read, valid),
            })
            .map_err(|e| match e {
                mpsc::TrySendError::Full(_) => Error::Overloaded,
                mpsc::TrySendError::Disconnected(_) => Error::Io,
            })?;
        self.reads.insert(self.number, cost);
        self.charges.insert(self.number, charge);
        Ok(self.number)
    }
    pub fn receive(&mut self) -> Option<Reply> {
        let r = match self.signal.try_recv(|| self.replies.try_recv()) {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) if self.count > 0 || !self.reads.is_empty() => {
                self.reads.clear();
                self.charges.clear();
                self.count = 1;
                Reply {
                    number: self.number,
                    result: Err(Error::Io),
                    size: self.bytes,
                }
            }
            _ => return None,
        };
        self.charges.remove(&r.number);
        if self.reads.remove(&r.number).is_none() {
            self.count -= 1;
            self.bytes -= r.size;
        }
        Some(r)
    }
    pub fn committed_inserts(&self) -> u64 {
        self.committed_inserts.load(Ordering::Acquire)
    }
    pub fn pending(&self) -> bool {
        self.count != 0
    }

    pub fn close(&mut self) {
        let Some(tx) = self.sender.take() else { return };
        self.closing = true;
        if tx
            .try_send(Job {
                number: 0,
                command: Command::Finish,
            })
            .is_err()
        {
            // The owner reports Cancelled on sender loss, never success.
            eprintln!("Cliploom: history shutdown request unavailable");
        }
    }

    /// Only an explicit Finish has a terminal receipt. An unsettled write
    /// deliberately disconnects without claiming it left a clean profile.
    pub(crate) fn take_close(&mut self) -> Option<Receiver<Result<(), Error>>> {
        if self.closing {
            self.finished.take()
        } else {
            None
        }
    }
}
impl Drop for Port {
    fn drop(&mut self) {
        self.sender.take();
        // In an ordinary explicit quit the shell consumes this receiver.
        // Also bound the fallback for an OS exit or an interrupted session.
        if let Some(finished) = self.finished.take() {
            match finished.recv_timeout(Duration::from_millis(500)) {
                Ok(Ok(())) => (),
                Ok(Err(Error::Cancelled)) if !self.closing => (),
                _ => eprintln!("Cliploom: history shutdown not confirmed"),
            }
        }
    }
}
