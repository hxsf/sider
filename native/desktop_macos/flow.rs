//! Exercise stale previews and a pause across real AppKit window hides.
//! Only this fixture publishes to its unique pasteboard.
use super::*;

const THIRD: &str = "合成记录三号";
const FOURTH: &str = "合成记录四号";
const NEXT: &str = "同文再复制 · 合成五号";
const HISTORY: [&str; 5] = [FIRST, SECOND, THIRD, FOURTH, NEXT];
// Wait longer than two normal poll intervals, even if a wake arrives early.
const HOLD: Duration = Duration::from_millis(800);

#[derive(Debug, Default, Clone, Copy)]
enum Step {
    #[default]
    Open,
    Preview,
    Changed(model::ViewKey),
    Conflict(NodeId),
    Keep,
    UpdateAgain(NodeId),
    Refresh(NodeId),
    Reselect(NodeId, usize),
    Reconfirm(NodeId),
    Copied(NodeId),
    Reopened(NodeId),
    Pause,
    Hiding(Recording),
    Wait(Recording, Instant),
    Resume,
    Priming,
    Capture,
    Verify,
}

#[derive(Default)]
pub(super) struct Flow {
    step: Step,
    generation: u64,
    original: Option<u64>,
    old_lease: Option<model::Lease>,
}

fn in_tree(ctx: &Context, text: &str) -> bool {
    ctx.accessibility().nodes.iter().any(|(_, n)| {
        n.value().is_some_and(|v| v.contains(text)) || n.label().is_some_and(|v| v.contains(text))
    })
}

fn preview(ctx: &mut Context) {
    let preview = if in_tree(ctx, "预览  Space") {
        "预览  Space"
    } else {
        "预览"
    };
    click(ctx, preview);
}

fn stale_click(ctx: &mut Context, old: NodeId) {
    assert!(!ctx.accessibility_action(ActionRequest {
        action: Action::Click,
        target_node: old,
        target_tree: TreeId::ROOT,
        data: None
    }));
}

impl Flow {
    pub(super) fn closing(&self) -> bool {
        matches!(self.step, Step::Keep)
    }

    fn publish(&mut self, b: &Bridge, text: &str, html: bool) {
        let before = b.private.generation().unwrap();
        b.publish(text, html);
        self.generation = b.private.generation().unwrap();
        assert_ne!(self.generation, before);
    }

    fn unchanged(&self, b: &Bridge, s: &Session<Desktop>, n: usize, writes: usize) {
        assert_eq!(b.private.generation(), Some(self.generation));
        assert_eq!(
            (s.stats(), s.count(), s.verified_writes()),
            ((n, writes, 0), n, writes)
        );
    }

    fn history(&self, s: &Session<Desktop>, n: usize) {
        assert_eq!(s.matching().len(), n);
        assert_eq!(s.matching().last().copied(), self.original);
        for (&id, &expected) in s.matching().iter().zip(HISTORY[..n].iter().rev()) {
            let row = s.row(id).unwrap();
            assert!(
                row.inline().unwrap().text == expected && row.has_html() == (expected == FIRST)
            );
        }
    }

    // Independent fixture observation, excluded from the adapter's read count.
    fn body(&self, b: &Bridge, text: &str) {
        let bytes = b
            .private
            .pasteboard()
            .dataForType(ns_string!("public.utf8-plain-text"))
            .unwrap();
        assert!(bytes.to_vec() == text.as_bytes());
        assert_eq!(b.private.generation(), Some(self.generation));
    }

    pub(super) fn hidden(&mut self, b: &Bridge, s: &Session<Desktop>, wake: cpui::Waker) {
        match self.step {
            Step::Keep => {
                self.unchanged(b, s, 2, 0);
                self.body(b, SECOND);
                self.step = Step::Open;
                b.toggle();
            }
            Step::Copied(spent) => {
                assert!(!s.busy() && s.selected.entry().is_none());
                assert_eq!(s.screen, Screen::Cards);
                let meta = b.private.adapter().metadata().unwrap();
                assert!(meta.own && meta.text && !meta.html);
                assert_ne!(self.generation, meta.generation);
                self.generation = meta.generation;
                self.unchanged(b, s, 4, 1);
                self.body(b, SECOND);
                self.step = Step::Reopened(spent);
                b.toggle();
            }
            Step::Hiding(state) => {
                assert_eq!(s.recording, state);
                if state == Recording::Paused {
                    self.publish(b, NEXT, true);
                    assert!(b.private.adapter().metadata().unwrap().html);
                }
                b.event(NativeEvent::Changed);
                self.step = Step::Wait(state, Instant::now());
                delay(wake, HOLD);
            }
            Step::Wait(state, since) if since.elapsed() >= HOLD => {
                assert_eq!(s.recording, state);
                assert_eq!(s.primed(), state == Recording::On);
                assert!(!self.old_lease.as_ref().unwrap().valid());
                self.unchanged(b, s, 4, 1);
                if state == Recording::Paused {
                    self.step = Step::Resume;
                    b.toggle();
                } else {
                    // Same text, new generation and no HTML. Only this copy
                    // may become a card after the new baseline.
                    self.publish(b, NEXT, false);
                    self.step = Step::Capture;
                }
            }
            Step::Capture if s.count() == 5 => {
                self.step = Step::Verify;
                b.toggle();
            }
            _ => (),
        }
    }

    pub(super) fn shown(
        &mut self,
        ctx: &mut Context,
        b: &Bridge,
        s: &mut Session<Desktop>,
    ) -> bool {
        match self.step {
            Step::Open => {
                assert_eq!(s.screen, Screen::Cards);
                if self.original.is_none() {
                    self.original = s.selected.entry();
                    self.history(s, 1);
                } else {
                    self.history(s, 2);
                }
                assert_eq!(s.selected.entry(), s.matching().first().copied());
                preview(ctx);
                self.step = Step::Preview;
            }
            Step::Preview if s.screen == Screen::Preview => {
                self.step = Step::Changed(s.selected.ready().unwrap());
                self.publish(b, HISTORY[s.count()], false);
            }
            Step::Changed(old) if s.new_items() == 1 => {
                assert_eq!(s.screen, Screen::Preview);
                assert_eq!(s.selected.ready(), Some(old));
                self.step = Step::Conflict(click(ctx, "复制纯文本"));
            }
            Step::Conflict(old) if s.screen == Screen::Conflict && !s.busy() => {
                assert!(
                    in_tree(ctx, "剪贴板已更新")
                        && !s.can_replace()
                        && !in_tree(ctx, "仍要替换…")
                        && !in_tree(ctx, "仅复制旧结果…")
                );
                if s.count() == 2 {
                    self.unchanged(b, s, 2, 0);
                    click(
                        ctx,
                        if in_tree(ctx, "保留当前内容") {
                            "保留当前内容"
                        } else {
                            "保留新内容"
                        },
                    );
                    self.step = Step::Keep;
                } else {
                    self.unchanged(b, s, 3, 0);
                    self.body(b, THIRD);
                    self.publish(b, FOURTH, false);
                    self.step = Step::UpdateAgain(old);
                }
            }
            Step::Keep if !s.visible => {
                assert!(
                    !in_tree(ctx, "保留新内容")
                        && !in_tree(ctx, "保留当前内容")
                        && !in_tree(ctx, "合成记录")
                );
                return false;
            }
            Step::UpdateAgain(old) if s.count() == 4 => {
                assert_eq!(s.screen, Screen::Conflict);
                assert!(
                    in_tree(ctx, "剪贴板已更新")
                        && !s.can_replace()
                        && !in_tree(ctx, "仍要替换…")
                        && !in_tree(ctx, "仅复制旧结果…")
                );
                click(
                    ctx,
                    if in_tree(ctx, "返回历史并刷新") {
                        "返回历史并刷新"
                    } else {
                        "刷新重选"
                    },
                );
                self.step = Step::Refresh(old);
            }
            Step::Refresh(old) if s.screen == Screen::Cards && s.anchor_ready() => {
                self.unchanged(b, s, 4, 0);
                self.body(b, FOURTH);
                self.history(s, 4);
                assert!(s.selected.entry().is_none() && s.new_items() == 0);
                assert!(
                    ctx.accessibility()
                        .nodes
                        .iter()
                        .any(|(_, n)| n.label() == Some("复制纯文本") && n.is_disabled())
                );
                stale_click(ctx, old);
                next_card(ctx, 1);
                self.step = Step::Reselect(old, 0);
            }
            Step::Reselect(old, i) if s.selected.entry() == Some(s.matching()[i]) => {
                self.unchanged(b, s, 4, 0);
                if i < 2 {
                    next_card(ctx, i + 2);
                    self.step = Step::Reselect(old, i + 1);
                } else {
                    assert!(
                        s.selected_row()
                            .is_some_and(|r| r.inline().unwrap().text == SECOND)
                    );
                    preview(ctx);
                    self.step = Step::Reconfirm(old);
                }
            }
            Step::Reconfirm(old) if s.screen == Screen::Preview => {
                // Even an enabled button on the same card must reject the
                // activation from the stale preview. Only a new click may write.
                self.unchanged(b, s, 4, 0);
                stale_click(ctx, old);
                let spent = click(ctx, "复制纯文本");
                assert_ne!(old, spent);
                self.step = Step::Copied(spent);
            }
            Step::Reopened(spent) => {
                assert_eq!(s.screen, Screen::Cards);
                self.history(s, 4);
                self.unchanged(b, s, 4, 1);
                stale_click(ctx, spent);
                self.old_lease = Some(s.epoch().lease());
                click(ctx, "暂停记录");
                self.step = Step::Pause;
            }
            Step::Pause if s.recording == Recording::Paused => {
                self.unchanged(b, s, 4, 1);
                assert!(!s.primed() && !self.old_lease.as_ref().unwrap().valid());
                assert_eq!(s.request_field_paste(), Err(Fault::Denied));
                self.step = Step::Hiding(Recording::Paused);
                b.toggle();
            }
            Step::Resume => {
                self.unchanged(b, s, 4, 1);
                self.history(s, 4);
                assert!(!in_tree(ctx, NEXT));
                assert_eq!(s.recording, Recording::Paused);
                click(ctx, "从下一次复制继续记录");
                self.step = Step::Priming;
            }
            Step::Priming if s.primed() && s.anchor_ready() => {
                self.unchanged(b, s, 4, 1);
                assert!(!in_tree(ctx, NEXT));
                assert_eq!(s.recording, Recording::On);
                assert_eq!(s.request_field_paste(), Err(Fault::Unavailable));
                self.step = Step::Hiding(Recording::On);
                b.toggle();
            }
            Step::Verify => {
                self.unchanged(b, s, 5, 1);
                self.history(s, 5);
                assert_eq!((s.screen, s.recording), (Screen::Cards, Recording::On));
                assert!(s.primed() && s.anchor_ready() && in_tree(ctx, NEXT));
                assert_eq!(s.selected.ready().unwrap().entry, s.matching()[0]);
                println!(
                    "M0_FLOW conflicts=2 kept=1 selection_cleared=1 reconfirmed=1 backfilled=0 resumed=1 adapter_reads=5 writes=1 sends=0"
                );
                return true;
            }
            _ => return false,
        }
        s.wake();
        false
    }
}
