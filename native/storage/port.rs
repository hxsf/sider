//! Session-side storage port. The owner receives commands in order and
//! returns numbered receipts. Only this side tracks outstanding budgets.
use super::{Command, Edit, Error, Read, Reply, read};
use crate::platform::Permit;
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender, SyncSender, TryRecvError},
    },
    thread::{self, JoinHandle},
};

pub(super) struct Job {
    pub(super) number: u64,
    pub(super) command: Command,
}
const MAX_PENDING: usize = 16;
const IN_FLIGHT: usize = 24 * 1024 * 1024;
pub(crate) struct Port {
    sender: Option<SyncSender<Job>>,
    replies: Receiver<Reply>,
    committed_inserts: Arc<AtomicU64>,
    join: Option<JoinHandle<Result<(), Error>>>,
    count: usize,
    bytes: usize,
    number: u64,
    reads: std::collections::HashMap<u64, usize>,
}

impl Port {
    pub(super) fn spawn(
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
        let join = thread::Builder::new()
            .name("clip-library".into())
            .spawn(move || run(rx, done, commits))?;
        Ok(Self {
            sender: Some(tx),
            replies,
            committed_inserts,
            join: Some(join),
            count: 0,
            bytes: 0,
            number: 0,
            reads: Default::default(),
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
        if self.count >= MAX_PENDING + if control { 8 } else { 0 } || self.bytes + size > IN_FLIGHT
        {
            return Err(Error::Overloaded);
        }
        self.number += 1;
        self.sender
            .as_ref()
            .ok_or(Error::Io)?
            .try_send(Job {
                number: self.number,
                command,
            })
            .map_err(|_| Error::Overloaded)?;
        self.bytes += size;
        self.count += 1;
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
        Ok(self.number)
    }
    pub fn receive(&mut self) -> Option<Reply> {
        let r = match self.replies.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) if self.count > 0 || !self.reads.is_empty() => {
                self.reads.clear();
                self.count = 1;
                Reply {
                    number: self.number,
                    result: Err(Error::Io),
                    size: self.bytes,
                }
            }
            _ => return None,
        };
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
        // Explicit exit is distinct from a dropped or interrupted owner.
        // Drop joins only after the active application loop has exited.
        if let Some(tx) = self.sender.take()
            && tx
                .try_send(Job {
                    number: 0,
                    command: Command::Finish,
                })
                .is_err()
        {
            eprintln!("Cliploom: history shutdown request unavailable");
        }
    }
}
impl Drop for Port {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(j) = self.join.take()
            && !matches!(j.join(), Ok(Ok(())))
        {
            eprintln!("Cliploom: history shutdown not confirmed");
        }
    }
}
