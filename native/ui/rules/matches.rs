//! Keep the ordered version references and the actual decisive rows. Do not
//! bring the clipboard, target or template answers into the rule manager.
use super::*;
use cliploom::{
    model::{Lease, ViewKey},
    rules::conditions::{Field, MatchMode},
};

struct Hit {
    pin: Pin,
    at: Option<usize>,
}

pub(super) struct Matches {
    lease: Lease,
    hits: Vec<Hit>,
    selected: Option<usize>,
}

#[derive(Clone, Copy)]
pub(super) struct Reason {
    pub multiple: bool,
    pub at: Option<usize>,
}

impl Reason {
    pub fn label(self, spec: &Spec) -> String {
        match self.at {
            // Any prefers a proven non-target predicate, even when a
            // target test matched earlier. Only the fallback points here.
            Some(i) if spec.conditions.tests[i].field == Field::Target => {
                format!("仅目标命中 · 第 {} 项", i + 1)
            }
            Some(i) => format!("满足任一 · 第 {} 项命中", i + 1),
            None if spec.conditions.tests.is_empty() => "未设条件 · 匹配全部".into(),
            None => format!("{} 项条件全部满足", spec.conditions.tests.len()),
        }
    }
}

impl Panel {
    pub(in crate::ui) fn open_matched_rules(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        view: ViewKey,
        request: u64,
    ) {
        if self.rules.is_some()
            || s.busy()
            || s.demo
            || s.library_blocked()
            || s.screen != Screen::Preview
            || s.editing_copy()
            || s.trying_template()
            || !s.target_available()
            || s.selected.ready() != Some(view)
        {
            return;
        }
        let Some(p) = s.preview().filter(|p| {
            p.view == view
                && p.request == request
                && !p.matched_pins.is_empty()
                && p.matched_pins.len() == p.paste_conditions(s.rules()).len()
        }) else {
            return;
        };
        let matches = Matches {
            lease: s.epoch().lease(),
            hits: p
                .matched_pins
                .iter()
                .zip(p.paste_conditions(s.rules()))
                .map(|(&pin, &at)| Hit { pin, at })
                .collect(),
            selected: (p.matched_pins.len() == 1).then_some(0),
        };
        if !matches.valid(s) {
            return;
        }
        s.show_settings();
        self.open_rules(ui, s, None);
        if let Some(m) = &mut self.rules {
            m.page = Page::Matches(matches);
        }
    }
}

impl Matches {
    pub(super) fn tag(&self) -> u64 {
        if self.selected.is_some() { 143 } else { 142 }
    }

    pub(super) fn back(&mut self) -> bool {
        self.hits.len() > 1 && self.selected.take().is_some()
    }

    pub(super) fn valid(&self, s: &State) -> bool {
        let book = s.rules();
        self.lease.valid()
            && !s.updating_rules()
            && !book.paused
            && self.hits.iter().all(|hit| {
                book.record(hit.pin.id)
                    .filter(|r| r.enabled && r.active == Some(hit.pin.revision))
                    .and_then(Record::published)
                    .is_some_and(|rule| {
                        rule.hook == Hook::Paste
                            && match rule.conditions.mode {
                                MatchMode::Any => {
                                    hit.at.is_some_and(|i| i < rule.conditions.tests.len())
                                }
                                MatchMode::All => hit.at.is_none(),
                            }
                    })
            })
    }

    pub(super) fn draw(&mut self, ui: &mut Ui<'_>, s: &State, busy: bool, w: f32) -> Event {
        let reason = |hit: &Hit| Reason {
            multiple: self.hits.len() > 1,
            at: hit.at,
        };
        if let Some(i) = self.selected {
            let hit = &self.hits[i];
            return published::detail(ui, s, hit.pin, false, busy, w, Some(reason(hit)));
        }
        let compact = w < 640.;
        let mut next = Event::Stay;
        ui.row()
            .w_fill()
            .h(if compact { 34 } else { 48 })
            .items_center()
            .gap(12)
            .children(|ui| {
                if icon_btn(ui, I::ArrowLeft, "返回规则列表") {
                    next = Event::Back;
                }
                ui.text("本次命中的粘贴规则")
                    .w_fill()
                    .font_bold()
                    .text_size(if compact { 16 } else { 21 });
                chip(ui, &format!("{} 条", self.hits.len()), TEAL, PALE);
            });
        if !matches!(next, Event::Stay) {
            return next;
        }
        ui.text("按命中顺序排列。粘贴目标已释放。")
            .text_color(MUTED)
            .text_size(13)
            .w_fill();
        line(ui);
        ui.scroll().fill().pr(7).children(|ui| {
            for (i, hit) in self.hits.iter().enumerate() {
                let Some(spec) = s.rules().pinned(hit.pin) else {
                    continue;
                };
                let version = format!("v{}", hit.pin.revision);
                let order = format!("{:02}", i + 1);
                ui.key(("hit", hit.pin), |ui| {
                    ui.row()
                        .w_fill()
                        .py(if compact { 7 } else { 14 })
                        .gap(if compact { 6 } else { 14 })
                        .items_center()
                        .children(|ui| {
                            ui.text(&order)
                                .font_semibold()
                                .text_color(TEAL)
                                .text_size(14);
                            ui.column().w_fill().gap(4).children(|ui| {
                                ui.text(&spec.name)
                                    .w_fill()
                                    .text_size(if compact { 14 } else { 17 })
                                    .font_semibold();
                                ui.text(reason(hit).label(spec))
                                    .text_size(13)
                                    .text_color(MUTED)
                                    .w_fill();
                            });
                            chip(ui, &version, TEAL, PALE);
                            let button = ui
                                .button("查看条件")
                                .outline()
                                .aria_label(format!("查看条件 · {order} {} {version}", spec.name));
                            if (if compact { button.small() } else { button }).clicked() {
                                self.selected = Some(i);
                            }
                        });
                    line(ui);
                });
            }
        });
        next
    }
}
