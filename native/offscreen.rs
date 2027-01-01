//! Exercise the shipping Panel and coordinator without starting a native event loop.
//! No instance lock, system clipboard, input injection or OS permission prompts.
use super::{shell::Shell, ui};
use cliploom::{
    platform::*,
    session::{Recording, Screen, Session},
};
use cpui::{
    Context, Key as InputKey, Offscreen, Shortcut,
    accesskit::{Action, ActionRequest, NodeId, Role, TreeId},
};
use std::{
    cell::RefCell,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

struct Contents {
    origin: Origin,
    generation: u64,
    unversioned_empty: bool,
    data: Payload,
    expected_mode: WriteMode,
    expected_representation: Option<Payload>,
    reject_next_write: Option<Fault>,
    own: bool,
    held: bool,
}

struct Board(Mutex<Contents>);

impl Clipboard for Board {
    // Exercise the two-step Windows conflict UI on an in-memory board.
    fn can_replace(&self) -> bool {
        true
    }

    fn inspect_empty_destination(&self, permit: &Permit) -> bool {
        let state = self.0.lock().unwrap();
        state.unversioned_empty
            && state.data.text.is_empty()
            && state.data.html.is_none()
            && state.data.image.is_none()
            && permit()
    }

    fn fill_empty(&self, data: &Payload, permit: &Permit) -> Written {
        let mut state = self.0.lock().unwrap();
        if !permit() {
            return Written::Rejected(Fault::Expired);
        }
        if !state.unversioned_empty
            || !state.data.text.is_empty()
            || state.data.html.is_some()
            || state.data.image.is_some()
        {
            return Written::Rejected(Fault::Changed);
        }
        // A successful test must select the special copy path and the exact
        // requested representation. A versioned write cannot stand in for it.
        assert_eq!(state.expected_mode, WriteMode::User);
        assert!(
            state
                .expected_representation
                .take()
                .is_some_and(|expected| expected == *data)
        );
        state.unversioned_empty = false;
        state.data = data.clone();
        state.generation += 1;
        state.own = true;
        Written::Complete(state.generation)
    }

    fn metadata(&self) -> Result<Meta, Fault> {
        let state = self.0.lock().unwrap();
        if state.unversioned_empty {
            return Err(Fault::Unavailable);
        }
        Ok(Meta {
            generation: state.generation,
            origin: state.origin.clone(),
            own: state.own,
            sensitive: false,
            text: !state.data.text.is_empty(),
            html: state.data.html.is_some(),
            image: state.data.image.as_ref().map(|picture| picture.kind),
            complete: false,
        })
    }

    fn read(&self, expected: &Meta, permit: &Permit) -> Result<Payload, Fault> {
        let state = self.0.lock().unwrap();
        assert!(!state.unversioned_empty && permit() && state.generation == expected.generation);
        Ok(state.data.clone())
    }

    fn write(&self, generation: u64, data: &Payload, mode: WriteMode, permit: &Permit) -> Written {
        let mut state = self.0.lock().unwrap();
        assert!(!state.unversioned_empty && permit() && state.generation == generation);
        assert_eq!(mode, state.expected_mode);
        state.expected_mode = WriteMode::User;
        if let Some(expected) = state.expected_representation.take() {
            assert!(*data == expected, "unexpected clipboard formats or content");
        } else {
            assert!(data.html.is_none() && data.image.is_none());
        }
        if let Some(reason) = state.reject_next_write.take() {
            return Written::Rejected(reason);
        }
        state.data = data.clone();
        state.generation += 1;
        state.own = true;
        Written::Complete(state.generation)
    }
}

thread_local! {
    static STARTED: RefCell<Option<(Arc<Board>, Sink)>> = const { RefCell::new(None) };
}

pub(super) struct Desktop {
    board: Arc<Board>,
}

impl Host for Desktop {
    fn start(sink: Sink) -> Result<Self, Fault> {
        let board = Arc::new(Board(Mutex::new(Contents {
            origin: Origin::Unknown,
            generation: 1,
            unversioned_empty: false,
            data: Payload::plain("synthetic before consent"),
            expected_mode: WriteMode::User,
            expected_representation: None,
            reject_next_write: None,
            own: false,
            held: false,
        })));
        STARTED.replace(Some((board.clone(), sink)));
        Ok(Self { board })
    }
    fn clipboard(&self) -> Arc<dyn Clipboard> {
        self.board.clone()
    }
    fn bind(&mut self, _: Binding, _: Option<Key>) -> Result<(), Fault> {
        Ok(())
    }
    fn tray_available(&self) -> bool {
        true
    }
    fn current_generation(&self) -> Option<u64> {
        let state = self.board.0.lock().unwrap();
        (!state.unversioned_empty).then_some(state.generation)
    }
    fn send_available(&self) -> bool {
        true
    }
    fn request_send_access(&mut self) {
        panic!("unexpected permission prompt")
    }
    fn can_check_digits(&self) -> bool {
        true
    }
    fn digit_release(&self, _: Key) -> Option<Permit> {
        let board = self.board.clone();
        Some(Arc::new(move || !board.0.lock().unwrap().held))
    }
    fn released(&self) -> bool {
        !self.board.0.lock().unwrap().held
    }
    fn restore(&mut self, _: &Target) -> Result<(), Fault> {
        panic!("unexpected focus return")
    }
    fn focused(&self, _: &Target) -> bool {
        panic!("unexpected target inspection")
    }
    fn focus_permit(&self, _: &Target) -> Permit {
        panic!("unexpected focus permit")
    }
    fn send(&mut self, _: &Target, _: u64, _: &Permit) -> Sent {
        panic!("unexpected dispatch")
    }
}

struct Fixture {
    ctx: Context,
    surface: Offscreen,
    shell: Shell,
    board: Arc<Board>,
    signal: Sink,
}

impl Fixture {
    fn new(width: f32, height: f32) -> Self {
        Self::with_storage(width, height, false)
    }

    fn new_library(width: f32, height: f32) -> Self {
        let mut f = Self::with_storage(width, height, true);
        f.wait(|s| !s.is_saving());
        assert!(f.state().library_available() && !f.state().library_blocked());
        f
    }

    fn with_storage(width: f32, height: f32, library: bool) -> Self {
        cpui::enable_input_isolation();
        let main = thread::current();
        let wake = cpui::Waker::new(move || main.unpark());
        let session = if library {
            Session::start_library_fixture(wake)
        } else {
            Session::start(wake, None)
        }
        .unwrap();
        let (board, signal) = STARTED.take().unwrap();
        let mut shell = Shell::new(None, false);
        shell.session = Some(session);
        let mut f = Self {
            ctx: Context::new(ui::theme()),
            surface: Offscreen::new(width, height, 1.).unwrap().with_buffers(3),
            shell,
            board,
            signal,
        };
        f.ctx.set_locale(cpui::Locale::zh_cn());
        f.frame();
        f
    }

    fn state(&self) -> &Session<Desktop> {
        self.shell.session.as_ref().unwrap()
    }
    // A forced offscreen canvas can otherwise make the design look correct
    // while the application's actual size request still uses a different page.
    fn assert_window(&mut self, width: f32, height: f32) {
        self.frame();
        assert_eq!(self.shell.panel.placed_size(1920., 1080.), (width, height));
        let small = self.shell.panel.placed_size(800., 552.);
        assert!(small.0 <= 768. && small.1 <= 528.);
    }
    fn frame(&mut self) {
        let session = self.shell.session.as_mut().unwrap();
        let pending = self.ctx.pending_panel_input()
            || session.awaiting_card_release() && self.ctx.pending_card_input();
        session.pump_with_pending_input(pending);
        if pending {
            session.cancel_copy_dismissal();
        }
        session.settle_copy_dismissal(false);
        if session.take_reset() {
            self.shell.panel.clear();
            self.ctx.reset_private_state();
            self.surface.invalidate();
        }
        if session.visible {
            let out = self.ctx.frame(&mut self.surface, &mut self.shell);
            assert!(out.clipboard.is_none() && out.clipboard_image.is_none());
        }
        let isolation = cpui::isolation_stats();
        assert_eq!((isolation.system_reads, isolation.system_writes), (0, 0));
    }

    fn wait(&mut self, ready: impl Fn(&Session<Desktop>) -> bool) {
        let stop = Instant::now() + Duration::from_secs(5);
        loop {
            self.frame();
            if ready(self.state()) {
                break;
            }
            assert!(
                Instant::now() < stop,
                "timeout on {:?}",
                self.state().screen
            );
            thread::park_timeout(Duration::from_millis(20));
        }
    }

    fn control(&self, role: Role, label: &str) -> NodeId {
        self.ctx
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| {
                node.role() == role && node.label() == Some(label) && !node.is_disabled()
            })
            .unwrap_or_else(|| panic!("control unavailable: {label} on {:?}", self.state().screen))
            .0
    }

    fn button(&self, label: &str) -> NodeId {
        self.control(Role::Button, label)
    }

    fn exposed(&self, text: &str) -> bool {
        self.ctx.accessibility().nodes.iter().any(|(_, n)| {
            [n.label(), n.value(), n.description(), n.placeholder()]
                .into_iter()
                .flatten()
                .any(|s| s.contains(text))
        })
    }

    fn action(&mut self, target: NodeId, action: Action) -> bool {
        self.ctx.accessibility_action(ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node: target,
            data: None,
        })
    }

    fn click(&mut self, label: &str) {
        self.press(self.button(label));
        self.release();
    }

    fn press(&mut self, id: NodeId) {
        // Drive CPUI hit testing as well as the accessibility path. A node
        // can be addressable even if its button is clipped by a narrow panel.
        let tree = self.ctx.accessibility();
        let rect = tree
            .nodes
            .iter()
            .find(|(i, _)| *i == id)
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let snapshot = self.surface.snapshot();
        assert!(
            rect.x0 >= 0.
                && rect.y0 >= 0.
                && rect.x1 <= snapshot.width as f64
                && rect.y1 <= snapshot.height as f64,
            "control outside the panel: {rect:?}"
        );
        self.ctx.input.pointer = Some((
            ((rect.x0 + rect.x1) / 2.) as f32,
            ((rect.y0 + rect.y1) / 2.) as f32,
        ));
        self.ctx.input.down = true;
        self.ctx.input.pressed = true;
        self.frame();
    }

    fn release(&mut self) {
        self.ctx.input.down = false;
        self.ctx.input.released = true;
        self.frame();
    }

    fn key(&mut self, key: InputKey) {
        self.ctx.input.push_shortcut(Shortcut::new(key));
        self.frame();
    }

    fn toggle(&mut self) {
        let generation = {
            let state = self.board.0.lock().unwrap();
            (!state.unversioned_empty).then_some(state.generation)
        };
        (self.signal)(NativeEvent::Panel(Invocation {
            generation,
            target: self.state().send_enabled.then(|| Target {
                token: 1,
                app: "合成验收接收端长名称测试".into(),
            }),
        }));
        self.frame();
    }

    fn publish(&mut self, text: &str) {
        let count = self.state().count();
        let mut state = self.board.0.lock().unwrap();
        state.generation += 1;
        state.unversioned_empty = false;
        state.own = false;
        state.data = Payload {
            text: text.into(),
            html: Some("<p>synthetic</p>".into()),
            image: None,
        };
        drop(state);
        (self.signal)(NativeEvent::Changed);
        self.wait(|s| s.count() == count + 1);
    }
}

#[test]
fn first_run_demo_and_settings_never_request_the_preexisting_body() {
    for (width, height) in [
        (1000., 460.),
        (768., 460.),
        (1120., 380.),
        (850., 300.),
        (360., 300.),
    ] {
        let mut f = Fixture::new(width, height);
        let consent = f.button("开启本次记录");
        f.click("试用示例");
        assert!(!f.action(consent, Action::Click));
        assert!(f.exposed("https://example.com/guide?id=42&utm_source=newsletter#install"));
        assert!(f.exposed("https://example.com/guide?id=42#install"));
        assert!(!f.exposed("模拟复制") && !f.exposed("开启本次记录"));
        let back = f.button("返回设置");
        f.click("查看示例卡片");
        assert!(!f.state().matching().is_empty());
        assert_eq!(f.state().matching().len(), f.state().examples.len());
        assert!(!f.action(back, Action::Click));
        f.click("模拟复制");
        assert!(f.exposed("模拟完成"));
        f.ctx.input.push_shortcut(Shortcut::command('f'));
        f.frame();
        f.ctx.input.text.push_str("备份");
        f.wait(|s| !s.searching() && s.matching().len() == 1);
        for key in ['a', 'c', 'x', 'v'] {
            f.ctx.input.push_shortcut(Shortcut::command(key));
            f.frame();
            assert_eq!(f.state().query, "备份");
        }
        f.click("偏好设置");
        for label in ["允许发送按键", "录制直接增强快捷键"] {
            assert!(
                f.ctx
                    .accessibility()
                    .nodes
                    .iter()
                    .any(|(_, n)| n.label() == Some(label) && n.is_disabled()),
                "{label}"
            );
        }
        f.click("运行状态");
        assert!(f.exposed("剪贴板适配层"));
        f.click("完成");
        let state = f.state();
        assert_eq!(state.screen, Screen::Start);
        assert_eq!(state.recording, Recording::Off);
        assert_eq!(state.stats(), (0, 0, 0));
        assert_eq!(f.board.0.lock().unwrap().generation, 1);
    }
}

#[test]
fn first_run_recorder_can_cancel_without_starting_collection() {
    for (w, h) in [(1000., 460.), (768., 460.), (360., 300.)] {
        let mut f = Fixture::new(w, h);
        f.click("录制面板快捷键");
        assert_eq!(f.state().recording_key(), Some(Binding::Panel));
        f.key(InputKey::Escape);
        assert!(f.state().visible && f.state().recording_key().is_none());
        assert_eq!(f.state().panel_key, Some(Key::DEFAULT_PANEL));
        f.key(InputKey::Escape);
        assert!(!f.state().visible);
        f.toggle();
        assert!(f.state().visible && f.state().recording_key().is_none());
        assert_eq!(f.state().recording, Recording::Off);
        assert_eq!(f.state().stats(), (0, 0, 0));
        assert_eq!(f.board.0.lock().unwrap().generation, 1);
    }
}

#[test]
fn first_example_returns_without_consent_and_never_replaces_the_history_demo() {
    for (w, h) in [(1000., 460.), (768., 460.), (360., 300.)] {
        let mut f = Fixture::new(w, h);
        for action in ["返回设置", "escape", "hide"] {
            f.click("试用示例");
            let prior = f.button("查看示例卡片");
            assert_eq!(f.state().recording, Recording::Off);
            assert!(!f.state().send_enabled && f.state().target_name().is_none());
            for key in ['c', 'x', 'v'] {
                f.ctx.input.push_shortcut(Shortcut::command(key));
                f.frame();
                assert!(f.exposed("返回设置"));
                assert_eq!(f.state().stats(), (0, 0, 0));
            }
            match action {
                "返回设置" => f.click(action),
                "escape" => f.key(InputKey::Escape),
                _ => {
                    f.toggle();
                    assert!(!f.state().visible);
                    f.toggle();
                }
            }
            assert!(f.state().visible && !f.state().demo);
            assert_eq!(f.state().screen, Screen::Start);
            assert_eq!(f.state().recording, Recording::Off);
            assert!(!f.action(prior, Action::Click));
            assert_eq!(f.state().stats(), (0, 0, 0));
            assert_eq!(f.board.0.lock().unwrap().generation, 1);
        }
        f.click("开启本次记录");
        f.wait(Session::primed);
        f.click("试用示例");
        assert!(f.exposed("模拟复制") && !f.exposed("查看示例卡片"));
        f.click("返回历史");
        assert_eq!(f.state().screen, Screen::Cards);
        assert_eq!(f.state().count(), 0);
        assert_eq!(f.state().stats(), (0, 0, 0));
    }
}

#[test]
fn default_panel_copies_only_the_explicit_selection_and_rejects_stale_actions() {
    for (width, height) in [(1120., 380.), (360., 300.)] {
        let mut f = Fixture::new(width, height);
        f.click("开启本次记录");
        f.wait(Session::primed);
        assert_eq!((f.state().count(), f.state().stats().0), (0, 0));
        f.toggle();
        assert!(!f.state().visible);
        f.publish("第一段 🧪");
        f.publish("第二段");
        f.toggle();
        assert!(!f.state().target_available() && !f.state().send_enabled);
        if width == 360. {
            f.click("下一条");
        } else {
            f.key(InputKey::Right);
        }
        f.key(InputKey::Enter);
        assert_eq!(f.state().stats(), (2, 0, 0));
        f.key(InputKey::Space);
        assert_eq!(f.state().screen, Screen::Preview);
        let copy = f.button("复制纯文本");
        if width == 360. {
            f.click("复制纯文本");
        } else {
            assert!(f.action(copy, Action::Click));
        }
        f.wait(|s| !s.busy() && !s.visible);
        assert!(!f.action(copy, Action::Click));
        f.toggle();
        assert!(f.state().visible && f.state().query.is_empty());
        assert_eq!(f.state().stats(), (2, 1, 0));
        assert_eq!(f.state().sent_count, 0);
        f.click("偏好设置");
        f.click("运行状态");
        assert!(f.exposed("代次与归属匹配 1 次"));
        assert!(f.exposed("尝试发送 0 次"));
        assert!(f.exposed("完整发出 0 次") && f.exposed("发送未知 0 次"));
        let state = f.board.0.lock().unwrap();
        assert!(state.own && state.data.html.is_none());
        assert_eq!(state.data.text, "第一段 🧪");
    }
}

#[test]
fn privacy_form_and_reopened_panel_keep_the_mask_out_of_the_accessibility_tree() {
    const MASK: &str = "synth-09";
    for (width, height) in [(1120., 380.), (360., 300.)] {
        let mut f = Fixture::new(width, height);
        f.click("偏好设置");
        f.click("隐私与历史");
        if width == 360. {
            f.ctx.input.pointer = Some((220., 155.));
            f.ctx.input.scroll = 300.;
            f.frame();
        }
        f.press(f.control(Role::CheckBox, "遮盖指定文字"));
        f.release();
        let field = f.control(Role::PasswordInput, "要遮盖的文字");
        f.press(field);
        f.release();
        f.ctx.input.text.push_str(MASK);
        f.frame();
        assert!(!f.exposed(MASK));
        f.click("应用保护");
        assert_eq!(f.state().policy.mask.as_deref(), Some(MASK));
        assert!(!f.action(field, Action::Focus));
        f.click("开启本次记录");
        f.wait(Session::primed);
        f.toggle();
        f.publish("合成 synth-09 🧪");
        f.toggle();
        assert!(f.exposed("合成 ••• 🧪") && !f.exposed(MASK));
        f.key(InputKey::Space);
        assert_eq!(f.state().screen, Screen::Preview);
        assert!(f.exposed("合成 ••• 🧪") && !f.exposed(MASK));
        assert!(!f.state().selected_row().unwrap().has_html());
        let copy = f.button("复制纯文本");
        (f.signal)(NativeEvent::Lock);
        f.frame();
        assert!(!f.state().visible && f.state().policy.mask.is_none());
        assert_eq!(f.ctx.accessibility().nodes.len(), 1);
        (f.signal)(NativeEvent::Unlock);
        f.frame();
        f.toggle();
        assert!(f.state().mask_reset_required() && f.state().recording == Recording::Paused);
        assert!(!f.action(copy, Action::Click));
        assert!(!f.exposed("合成") && !f.exposed(MASK));
        assert_eq!(f.state().stats(), (1, 0, 0));
    }
}

#[test]
fn a_search_return_only_selects_and_both_preview_exits_cancel_the_held_confirmation() {
    for back in 0..2 {
        let mut f = if back == 0 {
            Fixture::new(1120., 380.)
        } else {
            Fixture::new(360., 300.)
        };
        f.click("开启本次记录");
        f.wait(Session::primed);
        // A synthetic target with a held confirmation. Returning focus or
        // dispatching in this fixture is always an error.
        f.shell.session.as_mut().unwrap().set_send(true);
        f.wait(Session::primed);
        f.toggle();
        f.publish("sample 710");
        f.toggle();
        assert!(f.state().target_available());
        f.ctx.input.push_shortcut(Shortcut::command('f'));
        f.frame();
        f.ctx.input.text.push_str("710");
        f.wait(|s| !s.searching() && s.matching().len() == 1);
        f.key(InputKey::Enter);
        assert!(!f.state().busy() && f.state().selected.ready().is_some());
        f.key(InputKey::Space);
        assert_eq!(f.state().screen, Screen::Preview);
        f.board.0.lock().unwrap().held = true;
        f.key(InputKey::Enter);
        assert!(f.state().busy() && f.state().visible);
        let buttons: Vec<_> = f
            .ctx
            .accessibility()
            .nodes
            .into_iter()
            .filter(|(_, n)| n.role() == Role::Button && n.label() == Some("返回"))
            .map(|(id, _)| id)
            .collect();
        assert_eq!(buttons.len(), 2);
        // Let the confirmation key go after the cancel input arrived but
        // before the next coordinator update. Neither channel can lose it.
        if back == 0 {
            assert!(f.action(buttons[back], Action::Click));
        } else {
            f.press(buttons[back]);
        }
        f.board.0.lock().unwrap().held = false;
        f.frame();
        if back == 1 {
            assert!(f.state().busy());
            f.release();
        }
        f.frame();
        assert_eq!(f.state().screen, Screen::Cards);
        assert!(!f.state().busy() && !f.state().target_available());
        assert!(f.state().selected.ready().is_none());
        f.toggle();
        f.toggle();
        assert!(f.state().query.is_empty());
        assert_eq!(f.state().stats(), (1, 0, 0));
    }
}

#[test]
fn a_narrow_conflict_never_covers_the_keep_or_reselect_buttons() {
    let mut f = Fixture::new(360., 300.);
    f.click("开启本次记录");
    f.wait(Session::primed);
    f.toggle();
    f.publish("first");
    f.toggle();
    f.publish("second");
    f.click("复制纯文本");
    f.wait(|s| s.screen == Screen::Conflict);
    f.click("仅复制旧结果…");
    assert_eq!(f.state().screen, Screen::ConfirmReplace);
    let old = f.state().selected.ready().unwrap();
    let stale_button = f.button("覆盖并仅复制");
    f.press(stale_button);
    f.publish("third");
    assert_eq!(f.state().screen, Screen::Conflict);
    assert_eq!(f.state().selected.entry(), Some(old.entry));
    assert_ne!(f.state().selected.ready(), Some(old));
    assert!(!f.exposed("覆盖并仅复制"));
    assert!(!f.action(stale_button, Action::Click));
    f.release();
    assert_eq!(f.state().screen, Screen::Conflict);
    assert_eq!(f.state().stats(), (3, 0, 0));
    assert_eq!(f.board.0.lock().unwrap().data.text, "third");
    f.click("返回历史并刷新");
    assert!(f.state().selected.ready().is_none());
    f.click("下一条");
    f.publish("fourth");
    f.click("复制纯文本");
    f.wait(|s| s.screen == Screen::Conflict);
    f.click("保留当前内容");
    assert!(!f.state().visible);
    assert_eq!(f.state().stats(), (4, 0, 0));
    assert_eq!(f.board.0.lock().unwrap().data.text, "fourth");
}

#[test]
fn a_paused_confirmation_checks_the_live_token_before_accepting_a_click() {
    let mut f = Fixture::new(1120., 380.);
    f.click("开启本次记录");
    f.wait(Session::primed);
    f.toggle();
    f.publish("first");
    f.toggle();
    let session = f.shell.session.as_mut().unwrap();
    session.set_recording(Recording::Paused);
    session.query = "first".into();
    session.apply_filter();
    f.wait(|s| !s.searching());
    f.click("下一条");
    // No capture notifications will wake this session.
    f.board.0.lock().unwrap().generation += 1;
    f.click("复制纯文本");
    f.wait(|s| s.screen == Screen::Conflict);
    f.click("仅复制旧结果…");
    let old = f.state().selected.ready().unwrap();
    f.press(f.button("覆盖并仅复制"));
    f.board.0.lock().unwrap().generation += 1;
    f.release();
    assert_eq!(f.state().screen, Screen::Conflict);
    assert!(!f.state().busy());
    assert_eq!(f.state().stats(), (1, 0, 0));
    f.click("仅复制旧结果…");
    assert_eq!(f.state().screen, Screen::ConfirmReplace);
    assert_ne!(f.state().selected.ready(), Some(old));
    // A later change must also close the page without any confirmation input.
    f.board.0.lock().unwrap().generation += 1;
    f.wait(|s| s.screen == Screen::Conflict);
    assert_eq!(f.state().query, "first");
    assert_eq!(f.state().matching(), &[old.entry]);
    assert_eq!(f.state().selected.entry(), Some(old.entry));
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
fn candidate_selection_and_modified_space_cannot_grant_consent() {
    for key in [InputKey::Enter, InputKey::Space] {
        let mut f = Fixture::new(1120., 380.);
        let consent = f.button("开启本次记录");
        assert!(f.action(consent, Action::Focus));
        f.frame();
        assert_eq!(f.ctx.accessibility().focus, consent);
        f.ctx.input.push_shortcut(Shortcut::new(key).shift());
        f.frame();
        assert_eq!(f.state().recording, Recording::Off);
        f.ctx.input.preedit.push_str("候选");
        f.key(key);
        assert_eq!(f.state().recording, Recording::Off);
        f.ctx.input.preedit.clear();
        f.key(key);
        assert_eq!(f.state().recording, Recording::Off);
        f.key(key);
        f.wait(Session::primed);
        assert_eq!(f.state().stats(), (0, 0, 0));
    }
}

#[test]
fn finishing_composition_cannot_replay_consent_after_tab() {
    for key in [InputKey::Enter, InputKey::Space] {
        let mut f = Fixture::new(1120., 380.);
        let consent = f.button("开启本次记录");
        assert!(f.action(f.button("试用示例"), Action::Focus));
        f.frame();
        f.ctx.input.preedit.push_str("候选");
        f.frame();
        f.ctx.input.preedit.clear();
        f.ctx.input.push_shortcut(Shortcut::new(InputKey::Tab));
        f.key(key);
        assert_eq!(f.state().recording, Recording::Off);
        assert_eq!(f.ctx.accessibility().focus, consent);
        f.key(key);
        f.wait(Session::primed);
        assert_eq!(f.state().stats(), (0, 0, 0));
    }
}

#[test]
fn a_queued_cancel_wins_over_enter_in_the_same_batch() {
    for (click, redraw_first) in [(true, true), (true, false), (false, false)] {
        let mut f = Fixture::new(1120., 380.);
        f.click("开启本次记录");
        f.wait(Session::primed);
        f.shell.session.as_mut().unwrap().set_send(true);
        f.wait(Session::primed);
        f.toggle();
        f.publish("synthetic");
        f.toggle();
        if click {
            f.key(InputKey::Space);
            assert!(f.action(f.button("返回"), Action::Click));
        }
        f.ctx.input.push_shortcut(Shortcut::new(InputKey::Enter));
        if !click {
            f.ctx.input.push_shortcut(Shortcut::new(InputKey::Tab));
            f.ctx.input.push_shortcut(Shortcut::new(InputKey::Escape));
        }
        if redraw_first {
            // A renderer can process queued input before the next worker wake.
            f.ctx.frame(&mut f.surface, &mut f.shell);
        } else {
            f.frame();
        }
        f.frame();
        assert!(!f.state().busy());
        assert_eq!(f.state().stats(), (1, 0, 0));
        assert_eq!(f.state().sent_count, 0);
    }
}

// Release-only diagnostic, no graphics session. Time ends after the real CPUI
// frame and accessibility tree show the expected result. It excludes window
// activation, physical keyboard latency and native clipboard services.
#[test]
#[ignore = "T08 synthetic offscreen stress, run separately in release mode"]
fn repeated_reopen_and_search_at_history_limit() {
    use cliploom::model::{HISTORY_BYTES, HISTORY_LIMIT};

    let filler = "中文数据 abcDE 🧪 ";
    let data = filler.repeat((HISTORY_BYTES / HISTORY_LIMIT - 80) / filler.len());
    for round in 1..=3 {
        let mut f = Fixture::new(1120., 380.);
        f.click("开启本次记录");
        f.wait(Session::primed);
        f.toggle();
        let mut total = 0;
        for id in 0..HISTORY_LIMIT {
            f.publish(&format!("条目 #{id:02}#\n{data}"));
            total += f.board.0.lock().unwrap().data.size();
        }
        assert!((HISTORY_BYTES - 4096..=HISTORY_BYTES).contains(&total));
        let mut samples = Vec::new();
        let mut old = None;
        for i in 0..105 {
            let start = Instant::now();
            f.toggle();
            assert!(f.state().visible && f.state().selected.ready().is_some());
            assert_eq!(f.state().matching().len(), HISTORY_LIMIT);
            assert!(f.exposed("条目 #23#") && f.state().query.is_empty());
            let current = f.button("复制纯文本");
            let show = start.elapsed();
            if let Some(id) = old.replace(current) {
                assert!(!f.action(id, Action::Click));
            }
            f.ctx.input.push_shortcut(Shortcut::command('f'));
            f.frame();
            f.ctx.input.push_shortcut(Shortcut::command('z'));
            f.frame();
            assert!(f.state().query.is_empty());
            let query = format!("#{:02}#", i % HISTORY_LIMIT);
            let start = Instant::now();
            f.ctx.input.text.push_str(&query);
            f.wait(|s| !s.searching() && s.query == query && s.matching().len() == 1);
            assert!(f.exposed(&format!("条目 {query}")));
            let search = start.elapsed();
            let start = Instant::now();
            f.toggle();
            assert!(!f.state().visible && f.state().query.is_empty());
            assert_eq!(f.ctx.accessibility().nodes.len(), 1);
            let hide = start.elapsed();
            samples.push((show.as_micros(), search.as_micros(), hide.as_micros()));
        }
        assert_eq!(f.state().stats(), (HISTORY_LIMIT, 0, 0));
        assert_eq!(f.state().sent_count, 0);
        for (index, (show, search, hide)) in samples.into_iter().enumerate() {
            println!("M0_OFFSCREEN,{round},{index},{total},{show},{search},{hide}");
        }
    }
}

mod actions;
mod app_icons;
mod archive;
#[cfg(any(target_os = "macos", windows))]
mod artboard;
mod capabilities;
mod compose;
mod digits;
mod fill;
mod first_ime;
mod library;
#[cfg(any(target_os = "macos", windows))]
mod load;
mod merge;
mod paused;
#[cfg(any(target_os = "macos", windows))]
mod pictures;
mod read;
mod recorder;
mod reuse;
mod review;
mod rule_editor;
mod search;
mod sources;
mod stopped;
mod templates;

mod rules;

mod automatic;
