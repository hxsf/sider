//! The panel requests only visible images, never decodes synchronously and
//! retains no encoded payloads in its cache. No disk thumbnail files exist.
use super::*;
use crate::picture::{Picture, Raster};
use crate::runtime::budget::{self, Charge, Task};
use crate::wake::QueueSignal;
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        atomic::AtomicBool,
        mpsc::{self, Receiver, SyncSender},
    },
};

const CACHE_LIMIT: usize = 8 * 1024 * 1024;
type Key = (u64, bool);
struct Render {
    key: Key,
    source: Arc<Picture>,
    valid: Arc<AtomicBool>,
    charge: Charge,
}
struct Receipt {
    key: Key,
    result: Result<Arc<Raster>, Fault>,
    valid: Arc<AtomicBool>,
    _charge: Charge,
}
struct Lane {
    sender: SyncSender<Render>,
    output: Receiver<Receipt>,
    signal: QueueSignal,
}
impl Lane {
    fn try_recv(&self) -> Result<Receipt, mpsc::TryRecvError> {
        self.signal.try_recv(|| self.output.try_recv())
    }

    fn start(wake: Wake) -> Result<Self, Fault> {
        let (sender, requests) = mpsc::sync_channel::<Render>(budget::RENDER);
        let (results, output) = mpsc::sync_channel(2);
        let signal = QueueSignal::default();
        let notify = signal.clone();
        std::thread::Builder::new()
            .name("clip-picture".into())
            .spawn(move || {
                for work in requests {
                    if !work.valid.load(Ordering::Acquire) {
                        continue;
                    }
                    let result = work
                        .source
                        .render(if work.key.1 { 960 } else { 320 })
                        .map(Arc::new);
                    drop(work.source);
                    if !work.valid.load(Ordering::Acquire) {
                        continue;
                    }
                    if results
                        .send(Receipt {
                            key: work.key,
                            result,
                            valid: work.valid,
                            _charge: work.charge,
                        })
                        .is_err()
                    {
                        break;
                    }
                    notify.posted(&wake)
                }
            })
            .map_err(|_| Fault::Unavailable)?;
        Ok(Self {
            sender,
            output,
            signal,
        })
    }
}
#[derive(Default)]
pub(super) struct Pictures {
    lane: Option<Lane>,
    pending: HashMap<Key, Arc<AtomicBool>>,
    cache: VecDeque<(Key, Arc<Raster>)>,
    failed: Vec<Key>,
    bytes: usize,
}
impl Pictures {
    pub(super) fn clear(&mut self) {
        for (_, flag) in self.pending.drain() {
            flag.store(false, Ordering::Release)
        }
        self.cache.clear();
        self.failed.clear();
        self.bytes = 0;
        if let Some(worker) = self.lane.as_ref() {
            while worker.try_recv().is_ok() {}
        }
    }
    pub(super) fn prune(&mut self, history: &History) {
        self.pending.retain(|(id, _), flag| {
            let keep = history.get(*id).is_some();
            if !keep {
                flag.store(false, Ordering::Release)
            }
            keep
        });
        self.cache.retain(|((id, _), item)| {
            if history.get(*id).is_some() {
                true
            } else {
                self.bytes -= item.rgba.len();
                false
            }
        });
        self.failed.retain(|(id, _)| history.get(*id).is_some());
    }
    fn queue(
        &mut self,
        key: Key,
        source: Arc<Picture>,
        wake: Wake,
        charge: Charge,
    ) -> Result<(), Fault> {
        if self.lane.is_none() {
            self.lane = Some(Lane::start(wake)?)
        }
        if key.1 {
            self.pending.retain(|&(_, detail), flag| {
                if detail {
                    flag.store(false, Ordering::Release)
                }
                !detail
            })
        }
        let valid = Arc::new(AtomicBool::new(true));
        let lane = self.lane.as_ref().unwrap();
        let request = Render {
            key,
            source,
            valid: valid.clone(),
            charge,
        };
        // A charge includes the physical slot, even for an obsolete render
        // still waiting to be drained. Its release wakes deferred requests.
        lane.sender
            .try_send(request)
            .map_err(|_| Fault::Unavailable)?;
        self.pending.insert(key, valid);
        Ok(())
    }
}

impl<H: Host> Session<H> {
    pub fn picture_selected(&self) -> bool {
        self.selected
            .entry()
            .and_then(|id| self.row(id))
            .is_some_and(|e| e.picture_meta().is_some())
    }
    pub fn picture(&mut self, id: u64, detail: bool) -> Option<Arc<Raster>> {
        if !self.visible
            || self.demo
            || self.quit
            || self.locked
            || self.storage_busy()
            || !self.matches.contains(&id)
            || detail && self.selected.entry() != Some(id)
        {
            return None;
        }
        let info = self.row(id)?.picture_meta()?;
        // Both views would produce identical pixels for a small image.
        let key = (id, detail && info.width.max(info.height) > 320);
        if let Some(i) = self.images.cache.iter().position(|(hit, _)| *hit == key) {
            let pair = self.images.cache.remove(i)?;
            let raster = pair.1.clone();
            self.images.cache.push_back(pair);
            return Some(raster);
        }
        if !self.images.pending.contains_key(&key) && !self.images.failed.contains(&key) {
            if self.selected.entry() == Some(id) {
                let art = self.selected_row()?.inline()?.image.clone()?;
                self.enqueue_image(key, art, Task::Selection);
            } else {
                let row = self.row(id)?.clone();
                if let Some(art) = row.inline().and_then(|d| d.image.clone()) {
                    self.enqueue_image(key, art, Task::Thumbnail)
                } else if self.queue_thumbnail(row).is_err() {
                    self.images.failed.push(key);
                }
            }
        }
        None
    }
    fn enqueue_image(&mut self, key: Key, art: Arc<Picture>, task: Task) {
        let output = if key.1 { budget::LARGE } else { budget::THUMB };
        let Some(charge) = self.workers.budget.claim(task, art.bytes.len() + output) else {
            if matches!(task, Task::Selection) && self.message.is_none() {
                self.message = Some(WAITING);
            }
            return;
        };
        if self.message == Some(WAITING) && matches!(task, Task::Selection) {
            self.message = None;
        }
        match self
            .images
            .queue(key, art, self.workers.signals.wake.clone(), charge)
        {
            Ok(()) | Err(Fault::Busy) => (),
            Err(_) => {
                self.images.failed.push(key);
                self.message = Some("暂时无法显示图片");
            }
        }
    }
    pub(super) fn finish_thumbnail(
        &mut self,
        id: u64,
        result: Result<crate::storage::ReadResult, Fault>,
    ) {
        let key = (id, false);
        if self.images.pending.contains_key(&key)
            || self.images.cache.iter().any(|(k, _)| *k == key)
        {
            return;
        }
        match result {
            Ok(crate::storage::ReadResult::Thumbnail(art)) => {
                self.enqueue_image(key, art, Task::Render)
            }
            _ => self.images.failed.push(key),
        }
    }
    pub(super) fn receive_picture(&mut self) -> bool {
        let Some(lane) = self.images.lane.as_ref() else {
            return false;
        };
        let message = match lane.try_recv() {
            Ok(item) => item,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.images.lane = None;
                self.images
                    .failed
                    .extend(self.images.pending.drain().map(|(key, _)| key));
                if self.visible {
                    self.message = Some("图片预览已停止，请重新打开面板");
                }
                return false;
            }
        };
        if !message.valid.load(Ordering::Acquire)
            || !self
                .images
                .pending
                .get(&message.key)
                .is_some_and(|v| Arc::ptr_eq(v, &message.valid))
        {
            return true;
        }
        self.images.pending.remove(&message.key);
        if !self.visible || self.locked || self.quit || self.history.get(message.key.0).is_none() {
            return true;
        }
        match message.result {
            Ok(raster) => {
                self.images.bytes += raster.rgba.len();
                self.images.cache.push_back((message.key, raster));
                while self.images.bytes > CACHE_LIMIT || self.images.cache.len() > 80 {
                    if let Some((_, old)) = self.images.cache.pop_front() {
                        self.images.bytes -= old.rgba.len();
                    } else {
                        break;
                    }
                }
            }
            Err(_) => {
                self.images.failed.push(message.key);
                self.message = Some("这张图片不可预览，请重新复制")
            }
        }
        self.wake();
        true
    }
    pub fn can_copy_image(&self) -> bool {
        self.visible
            && !self.busy()
            && !self.demo
            && !self.locked
            && !self.quit
            && !self.storage_busy()
            && (self.anchor_ready() || self.may_fill_empty())
            && !matches!(self.recording, Recording::Off | Recording::Stopped)
            && self.picture_selected()
            && self.selected_row().is_some()
            && self.selected.ready().is_some_and(|key| {
                self.images
                    .cache
                    .iter()
                    .any(|((id, _), _)| *id == key.entry)
            })
    }
    pub fn images_enabled(&self) -> bool {
        self.policy.images
    }
    pub fn set_images(&mut self, enable: bool) {
        if !cfg!(any(windows, target_os = "macos"))
            || self.locked
            || self.quit
            || self.busy()
            || self.storage_busy()
            || self.is_saving()
            || matches!(self.recording, Recording::Off | Recording::Stopped)
            || self.policy.images == enable
            || (enable && (self.policy.mask.is_some() || self.mask_reset_required))
        {
            return;
        }
        self.retire_feedback();
        self.invalidate();
        self.policy.images = enable;
        self.persist_controls(false);
        self.resume_monitor();
        self.message = Some(if enable {
            "将从下一次复制开始记录静态图片"
        } else {
            "已停止记录新图片，已有图片仍可手动删除"
        });
        self.wake()
    }
    pub fn can_keep_format(&self) -> bool {
        self.visible
            && !self.demo
            && !self.locked
            && !self.quit
            && self.screen == Screen::Preview
            && !self.busy()
            && self.actions.rich_allowed
            && self.preview().is_some_and(|p| {
                p.ready()
                    && !p.frozen
                    && (!p.has_steps() || self.manual_output() == Some(ManualOutput::Rich))
            })
    }
    pub fn rich_output(&self) -> bool {
        self.actions.rich && self.preview().is_some()
    }
    pub fn set_rich_output(&mut self, enabled: bool) {
        if !self.can_keep_format()
            || self.actions.rich == enabled
            || self.editing_copy()
            || self.preview().is_some_and(|p| p.has_steps())
        {
            return;
        }
        self.release_target();
        self.actions.rich = enabled;
        let request = self.serial();
        if let Some(p) = self.actions.shown.as_mut() {
            p.request = request
        }
        self.message = None;
        self.wake()
    }
}

const WAITING: &str = "图片较多，正在等待预览";

#[test]
fn clearing_an_unpainted_thumbnail_rearms_the_next_window() {
    let mut pictures = Pictures::default();
    let budget = budget::Budget::default();
    let (tx, rx) = mpsc::channel();
    let wake = Wake::new(move || tx.send(()).unwrap());
    for _ in 0..2 {
        let charge = budget.claim(Task::Render, budget::THUMB).unwrap();
        pictures
            .queue(
                (1, false),
                crate::picture::fixture().image.unwrap(),
                wake.clone(),
                charge,
            )
            .unwrap();
        rx.recv_timeout(Duration::from_secs(8)).unwrap();
        pictures.clear();
        assert_eq!(budget.levels(), (0, 0, 0));
    }
}
