//! The panel requests only visible images, never decodes synchronously and
//! retains no encoded payloads in its cache. No disk thumbnail files exist.
use super::*;
use crate::picture::{Picture, Raster};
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
}
struct Receipt {
    key: Key,
    result: Result<Arc<Raster>, Fault>,
    valid: Arc<AtomicBool>,
}
struct Lane {
    sender: SyncSender<Render>,
    output: Receiver<Receipt>,
    space_needed: Arc<AtomicBool>,
}
impl Lane {
    fn start(wake: cpui::Waker) -> Result<Self, Fault> {
        let (sender, requests) = mpsc::sync_channel::<Render>(8);
        let (results, output) = mpsc::sync_channel(2);
        let space_needed = Arc::new(AtomicBool::new(false));
        let waiting = space_needed.clone();
        std::thread::Builder::new()
            .name("clip-picture".into())
            .spawn(move || {
                for work in requests {
                    // Coalesce a full lane to one retry when a slot actually
                    // opens, including when this particular job was retired.
                    if waiting.swap(false, Ordering::AcqRel) {
                        wake.wake()
                    }
                    if !work.valid.load(Ordering::Acquire) {
                        continue;
                    }
                    let result = work
                        .source
                        .render(if work.key.1 { 960 } else { 320 })
                        .map(Arc::new);
                    if !work.valid.load(Ordering::Acquire) {
                        continue;
                    }
                    if results
                        .send(Receipt {
                            key: work.key,
                            result,
                            valid: work.valid,
                        })
                        .is_err()
                    {
                        break;
                    }
                    wake.wake()
                }
            })
            .map_err(|_| Fault::Unavailable)?;
        Ok(Self {
            sender,
            output,
            space_needed,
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
            worker.space_needed.store(false, Ordering::Release);
            while worker.output.try_recv().is_ok() {}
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
    fn queue(&mut self, key: Key, source: Arc<Picture>, wake: cpui::Waker) -> Result<(), Fault> {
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
        };
        use mpsc::TrySendError::{Disconnected, Full};
        match lane.sender.try_send(request) {
            Ok(()) => (),
            Err(Disconnected(_)) => return Err(Fault::Unavailable),
            Err(Full(request)) => {
                lane.space_needed.store(true, Ordering::Release);
                // The consumer may have drained the last job before seeing
                // the flag. A single retry covers that race without polling.
                match lane.sender.try_send(request) {
                    Ok(()) => (),
                    Err(Full(_)) => return Err(Fault::Busy),
                    Err(Disconnected(_)) => return Err(Fault::Unavailable),
                }
            }
        }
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
        self.row(id)?.picture_meta()?;
        let key = (id, detail);
        if let Some(i) = self.images.cache.iter().position(|(hit, _)| *hit == key) {
            let pair = self.images.cache.remove(i)?;
            let raster = pair.1.clone();
            self.images.cache.push_back(pair);
            return Some(raster);
        }
        if !self.images.pending.contains_key(&key) && !self.images.failed.contains(&key) {
            if self.selected.entry() == Some(id) {
                let art = self.selected_row()?.inline()?.image.clone()?;
                self.enqueue_image(key, art);
            } else {
                let row = self.row(id)?.clone();
                if let Some(art) = row.inline().and_then(|d| d.image.clone()) {
                    self.enqueue_image(key, art)
                } else if self.queue_thumbnail(row).is_err() {
                    self.images.failed.push(key);
                }
            }
        }
        None
    }
    fn enqueue_image(&mut self, key: Key, art: Arc<Picture>) {
        match self
            .images
            .queue(key, art, self.workers.signals.wake.clone())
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
            Ok(crate::storage::ReadResult::Thumbnail(art)) => self.enqueue_image(key, art),
            _ => self.images.failed.push(key),
        }
    }
    pub(super) fn receive_picture(&mut self) -> bool {
        let Some(lane) = self.images.lane.as_ref() else {
            return false;
        };
        let message = match lane.output.try_recv() {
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
            && self
                .preview()
                .is_some_and(|p| p.ready() && !p.has_steps() && !p.frozen)
    }
    pub fn rich_output(&self) -> bool {
        self.actions.rich && self.preview().is_some()
    }
    pub fn set_rich_output(&mut self, enabled: bool) {
        if !self.can_keep_format() || self.actions.rich == enabled || self.editing_copy() {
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
