//! Order only indexes the current preview's manual instructions. It never
//! keeps a copy of an input, link parameter, template answer or target.
use super::*;
use cliploom::model::ViewKey;

pub(in crate::ui) struct Order {
    key: ViewKey,
    pub(in crate::ui) original: usize,
    sequence: Vec<usize>,
    revision: u64,
}

fn available(s: &State, p: &Preview) -> bool {
    p.steps.len() >= 2
        && !p.pending
        && !p.bypass
        && !p.frozen
        && p.missing.is_none()
        && s.selected.ready() == Some(p.view)
        && (s.demo || !s.mask_reset_required())
        && !s.busy()
        && !s.trying_template()
        && !s.editing_copy()
}

impl Order {
    pub(super) fn new(s: &State, key: ViewKey) -> Option<Self> {
        let p = s.preview().filter(|p| p.view == key && available(s, p))?;
        Some(Self {
            key,
            original: p.steps.len(),
            sequence: (0..p.steps.len()).collect(),
            revision: 0,
        })
    }
    pub(in crate::ui) fn current(&self, s: &State) -> bool {
        s.preview().is_some_and(|p| {
            self.key == p.view && p.steps.len() == self.original && available(s, p)
        })
    }
    fn changed(&self) -> bool {
        self.sequence.iter().copied().ne(0..self.original)
    }
}

pub(super) fn entry(
    ui: &mut Ui<'_>,
    s: &State,
    p: &Preview,
    compact: bool,
    edit: &mut Option<Edit>,
) {
    if p.steps.len() < 2 || p.bypass || p.frozen || p.missing.is_some() {
        return;
    }
    if ui.key(("order", p.request, p.view.revision), |ui| {
        let b = ui
            .button("排序")
            .small()
            .ghost()
            .icon(I::ListOrdered)
            .tooltip("调整顺序或移除手动步骤")
            .aria_label("调整手动步骤")
            .disabled(!available(s, p));
        if compact { b.icon_only() } else { b }.clicked()
    }) {
        *edit = Some(Edit::Order(p.view));
    }
}

enum Change {
    Move(usize, usize),
    Remove(usize),
    Reset,
    Cancel,
    Apply,
}

fn control(ui: &mut Ui<'_>, icon: I, label: &str, description: &str, disabled: bool) -> bool {
    let action = format!("{description} · {label}");
    ui.button(label)
        .icon(icon)
        .small()
        .icon_only()
        .ghost()
        .tooltip(&action)
        .aria_label(&action)
        .disabled(disabled)
        .clicked()
}

impl Panel {
    pub(super) fn arrange_steps(&mut self, ui: &mut Ui<'_>, s: &mut State, ime: bool) {
        let (Some(p), Some(order)) = (s.preview(), self.order.as_mut()) else {
            return;
        };
        let (w, h) = ui.window_size();
        let small = w < 650. || h < 415.;
        let changed = order.changed();
        let mut action = None;
        let locked = ime || !ui.window_focused();
        ui.column()
            .fill()
            .p(if small { 12 } else { 24 })
            .gap(if small { 8 } else { 15 })
            .children(|ui| {
                ui.row()
                    .h(34)
                    .w_fill()
                    .gap(10)
                    .items_center()
                    .children(|ui| {
                        glyph(ui, I::ListOrdered, 21., TEAL);
                        ui.text("调整手动步骤")
                            .text_size(if small { 18 } else { 21 })
                            .font_bold();
                        ui.row().h_fill().w_fill().drag_window();
                        chip(ui, &format!("{} 步", order.sequence.len()), TEAL, PALE);
                    });
                ui.text(if p.automatic {
                    "规则步骤始终先执行。这里只调整手动步骤，应用后重新计算预览。"
                } else {
                    "应用后从原输入重新计算，不改变历史或剪贴板。"
                })
                .w_fill()
                .text_color(MUTED)
                .line_height(18)
                .text_size(13);
                line(ui);
                ui.scroll().fill().pr(10).gap(7).children(|ui| {
                    if order.sequence.is_empty() {
                        ui.text("手动步骤将全部移除。可还原顺序或取消。")
                            .w_fill()
                            .text_color(WARN)
                            .text_size(14);
                    }
                    for (index, &source) in order.sequence.iter().enumerate() {
                        let op = p.steps[source];
                        let label = op.title();
                        // A repeated template can carry a different answer at
                        // each position. Identify it without displaying a value.
                        let moved = (source != index).then(|| format!("原第 {} 步", source + 1));
                        let mut desc = format!("第 {} 步 · {label}", index + 1);
                        if let Some(from) = &moved {
                            desc.push_str(" · ");
                            desc.push_str(from);
                        }
                        ui.key((order.revision, index, source), |ui| {
                            ui.row()
                                .w_fill()
                                .h(if small { 42 } else { 52 })
                                .px(if small { 6 } else { 14 })
                                .rounded(10)
                                .bg(if source == index { WASH } else { PALE })
                                .border(1, STROKE)
                                .gap(if small { 2 } else { 9 })
                                .items_center()
                                .children(|ui| {
                                    ui.text(format!("{:02}", index + 1))
                                        .font_semibold()
                                        .text_size(14)
                                        .text_color(TEAL)
                                        .w(if small { 22 } else { 32 });
                                    ui.text(label)
                                        .font_medium()
                                        .text_size(if small { 14 } else { 16 })
                                        .truncate()
                                        .w_fill()
                                        .tooltip(&desc);
                                    if let Some(from) = &moved {
                                        ui.text(from).text_color(MUTED).text_size(13);
                                    }
                                    if control(ui, I::ArrowUp, "上移", &desc, locked || index == 0)
                                    {
                                        action = Some(Change::Move(index, index.saturating_sub(1)));
                                    }
                                    if control(
                                        ui,
                                        I::ArrowDown,
                                        "下移",
                                        &desc,
                                        locked || index + 1 == order.sequence.len(),
                                    ) {
                                        action = Some(Change::Move(index, index + 1));
                                    }
                                    if control(ui, I::Trash, "移除", &desc, locked) {
                                        action = Some(Change::Remove(index));
                                    }
                                });
                        });
                    }
                });
                line(ui);
                ui.key(("confirm", order.revision), |ui| {
                    ui.row()
                        .h(if small { 34 } else { 42 })
                        .w_fill()
                        .items_center()
                        .gap(if small { 5 } else { 10 })
                        .children(|ui| {
                            if ui
                                .button("还原顺序")
                                .small()
                                .ghost()
                                .aria_description("恢复进入此页时的步骤和顺序")
                                .disabled(locked || !changed)
                                .clicked()
                            {
                                action = Some(Change::Reset);
                            }
                            ui.spacer();
                            if ui
                                .button("取消")
                                .aria_label("取消调整步骤")
                                .small()
                                .outline()
                                .disabled(locked)
                                .clicked()
                            {
                                action = Some(Change::Cancel);
                            }
                            if ui
                                .button("应用并重算")
                                .aria_description("只更新预览，仍须单独确认复制或粘贴")
                                .small()
                                .primary()
                                .disabled(locked || !changed)
                                .clicked()
                            {
                                action = Some(Change::Apply);
                            }
                        });
                });
            });
        let Some(action) = action else { return };
        order.revision = order.revision.wrapping_add(1);
        match action {
            Change::Move(from, to) => order.sequence.swap(from, to),
            Change::Remove(slot) => {
                order.sequence.remove(slot);
            }
            Change::Reset => order.sequence = (0..order.original).collect(),
            Change::Cancel | Change::Apply => {
                if matches!(action, Change::Apply)
                    && let Err(e) = s.revise_manual_steps(order.key, &order.sequence)
                {
                    s.message = Some(e.message());
                }
                self.order = None;
                self.presented_action = None;
            }
        }
        ui.clear_focus();
        ui.request_repaint();
        s.wake();
    }
}
