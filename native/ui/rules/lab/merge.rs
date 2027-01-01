//! U32 offers a choice only for a reviewed stop. U33 starts a separate trial
//! at the parent's slot, with the same independent sample and no field values.
use super::*;
use cliploom::rules::{
    Op,
    conditions::{Field, kind_label},
    plan,
};
use cliploom::template::pattern;

mod desktop;

/// Display data for the selected pair only. No answers, outputs or trial
/// authority are transferred from the stopped run to the replacement.
pub(super) struct Pair {
    name: String,
    tail: String,
    manual: Option<Pin>,
    old_version: Option<String>,
    clean_markdown: bool,
    warning: Option<&'static str>,
    steps: Vec<(String, &'static str, bool)>,
    editing: bool,
    trace: bool,
}

impl Pair {
    pub(super) fn reviewed(s: &State, request: u64) -> Option<Self> {
        let Change::Merge { parent, draft } = s.merge_candidate(request)? else {
            return None;
        };
        let a = s.rules().pinned(parent)?;
        let b = s.rules().record(draft)?.draft.as_ref()?;
        let mut steps = Vec::new();
        let mut warning = None;
        let mut first = None;
        for (spec, added) in [(a, false), (b, true)] {
            for step in plan::expand(spec, s.rules(), s.templates()).ok()? {
                first.get_or_insert(step.op);
                let (title, detail) = match step.op {
                    Op::Transform(action) => (
                        action.title().to_owned(),
                        if added {
                            "追加到原规则的结果之后"
                        } else {
                            "保留原来的动作与执行顺序"
                        },
                    ),
                    Op::Template(pin) => {
                        let d = plan::definition(pin, s.templates())?;
                        let pattern = pattern::parse(&d.body).ok()?;
                        let required = pattern.fields().iter().any(|f| f.required);
                        if required {
                            warning = Some(if pin.id == 0 && pin.revision == 1 {
                                "直接增强缺标题等必填值时会停止，面板可补填"
                            } else {
                                "直接增强缺少必填值时会停止，面板可补填"
                            });
                        }
                        (
                            format!(
                                "{}   模板 v{}{}",
                                d.name,
                                d.revision,
                                rule_editor::pin_hint(s, step.op)
                            ),
                            if required {
                                "模拟填写只用于本次联测，实际使用时须重新填写"
                            } else {
                                "使用指定模板版本，不自动跟随新版"
                            },
                        )
                    }
                    Op::Workflow(_) => return None,
                };
                steps.push((title, detail, added));
            }
        }
        let manual = s.manual_template_candidate(request);
        let old_version = manual.and_then(|pin| {
            let latest = s.templates().latest(pin.id)?;
            (pin.revision < latest.revision).then(|| {
                format!(
                    "手动套用固定 v{}，当前版本为 v{}。",
                    pin.revision, latest.revision
                )
            })
        });
        Some(Self {
            clean_markdown: steps.len() == 2
                && first == Some(Op::Transform(cliploom::transform::Action::CleanLink))
                && manual == Some(Pin { id: 0, revision: 1 }),
            name: a.name.clone(),
            tail: b.name.clone(),
            manual,
            old_version,
            warning,
            steps,
            editing: false,
            trace: false,
        })
    }
}

impl Lab {
    pub(in crate::ui::rules) fn pair_heading(&self, s: &State) -> Option<String> {
        if self.merging() {
            Some(format!("{}   /   拟发布 v{}", self.name, self.version))
        } else {
            let r = self.report(s)?;
            s.merge_candidate(r.request)?;
            let single = if self.received == self.request {
                self.pairing.as_ref().is_some_and(|p| p.manual.is_some())
            } else {
                s.manual_template_candidate(r.request).is_some()
            };
            Some(
                if single {
                    "增强粘贴前   /   独立模板草稿"
                } else {
                    "增强粘贴前   /   独立草稿"
                }
                .into(),
            )
        }
    }

    pub(super) fn merging(&self) -> bool {
        matches!(self.change, Change::Merge { .. })
    }

    pub(super) fn title(&self) -> String {
        if let Change::Merge { parent, .. } = self.change {
            format!("{} · v{} → v{}", self.name, parent.revision, self.version)
        } else {
            format!("{} · v{}", self.name, self.version)
        }
    }

    pub(super) fn enter_merge(&mut self, s: &mut State, request: u64) {
        let change = match s.prepare_merge(request) {
            Ok(change) => change,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        self.reset_fields();
        self.outputs = false;
        if let Some(pair) = self.pairing.as_mut() {
            pair.trace = false;
        }
        if let Change::Merge { parent, draft } = change
            && matches!(self.change, Change::Publish(id) if id == draft)
            && let Some(record) = s.rules().record(parent.id)
            && let Some(original) = record.published()
        {
            self.name.clone_from(&original.name);
            self.version = record.versions.len() as u64 + 1;
            self.change = change;
        } else {
            self.error = Some("合并范围已变化，请返回规则列表重新选择");
        }
    }

    pub(super) fn describe_merge(ui: &mut Ui<'_>, s: &State, name: &str, change: &Change) {
        let Change::Merge { parent, draft } = *change else {
            return;
        };
        let Some(b) = s.rules().record(draft).and_then(|r| r.draft.as_ref()) else {
            return;
        };
        ui.text(format!(
            "在「{}」v{} 的结果上追加一次「{}」",
            name, parent.revision, b.name
        ))
        .font_semibold()
        .w_fill();
        ui.text("保留原流程引用。重新联测时请按需补填，确认发布前原版不变。")
            .text_color(MUTED)
            .text_size(13)
            .w_fill();
        line(ui);
        ui.text(format!("相同粘贴条件 · {}", b.conditions.mode.label()))
            .font_medium()
            .text_size(13)
            .text_color(TEAL)
            .w_fill();
        for test in &b.conditions.tests {
            let value = if test.field == Field::Kind {
                kind_label(&test.value).unwrap_or(&test.value)
            } else {
                &test.value
            };
            ui.text(format!(
                "{}{} · {value}",
                if test.not { "排除" } else { "" },
                test.field.label()
            ))
            .text_size(13)
            .w_fill();
        }
    }

    pub(super) fn pair_controls(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        busy: bool,
        seen: bool,
        proof: Option<u64>,
    ) -> Event {
        let (w, h) = ui.window_size();
        let desktop = management::shows_rail(w, h);
        let narrow = w < 640.;
        let merge = self.merging();
        let Some(pair) = &self.pairing else {
            return Event::Back;
        };
        if desktop {
            line(ui);
        }
        if !desktop || self.error.is_some() {
            let note = self.error.unwrap_or(if merge {
                pair.warning
                    .unwrap_or("发布后只更新前一条规则，独立草稿不启用")
            } else {
                pair.old_version
                    .as_deref()
                    .unwrap_or("独立草稿未执行。可保留草稿或追加到前一条规则。")
            });
            ui.text(note)
                .text_size(13)
                .text_color(if self.error.is_some() { WARN } else { MUTED })
                .w_fill()
                .truncate()
                .tooltip(note);
        }
        let mut leave = false;
        let mut alternate = false;
        let mut rerun = false;
        let mut commit = false;
        let primary = if merge {
            if desktop && s.rules().paused {
                format!("发布 v{}，保持暂停", self.version)
            } else if desktop {
                format!("发布并启用 v{}", self.version)
            } else if narrow {
                "发布新版".into()
            } else {
                "发布合并版本".into()
            }
        } else if desktop {
            if pair.name.chars().count() <= 9 {
                format!("追加到「{}」新草稿并试算", pair.name)
            } else {
                "追加到前一条规则的新草稿并试算".into()
            }
        } else if narrow {
            "合并说明".into()
        } else {
            "原位合并…".into()
        };
        let secondary = |ui: &mut Ui<'_>, label: &str, short: &str| {
            let b = ui
                .button(if narrow { short } else { label })
                .aria_label(label)
                .outline()
                .disabled(busy);
            (if desktop {
                b.w(168)
            } else if narrow {
                b.small().w_fill()
            } else {
                b.small()
            })
            .clicked()
        };
        let run = if self.filling() {
            "继续联测"
        } else if merge {
            "原位联测"
        } else {
            "运行联测"
        };
        ui.row()
            .w_fill()
            .items_center()
            .h(if desktop { 64 } else { 35 })
            .gap(if desktop {
                16
            } else if narrow {
                4
            } else {
                8
            })
            .children(|ui| {
                leave = if merge {
                    secondary(ui, "返回独立草稿", "返回草稿")
                } else {
                    secondary(ui, "保留独立草稿", "保留草稿")
                };
                if !narrow {
                    ui.spacer();
                }
                if !desktop || merge && proof.is_none() {
                    rerun = ui
                        .button(run)
                        .small()
                        .outline()
                        .disabled(
                            busy || desktop && self.request.is_some() && self.report(s).is_none(),
                        )
                        .clicked();
                }
                if merge {
                    alternate = secondary(ui, "只保存草稿", "只存草稿");
                } else if pair.manual.is_some() {
                    alternate = secondary(ui, "保留手动套用", "手动套用");
                }
                commit = ui.key(("pair-primary", merge, proof), |ui| {
                    let b = ui
                        .button(&primary)
                        .aria_label(if merge {
                            "发布合并版本"
                        } else {
                            "原位合并…"
                        })
                        .aria_description(&primary)
                        .primary()
                        .disabled(busy || proof.is_none());
                    (if desktop {
                        b.w(if merge { 220 } else { 342 })
                    } else if narrow {
                        b.small().w_fill()
                    } else {
                        b.small()
                    })
                    .clicked()
                });
            });
        if busy {
            return Event::Stay;
        }
        if leave {
            if let Change::Merge { draft, .. } = self.change
                && let Some(b) = s.rules().record(draft).and_then(|r| r.draft.clone())
            {
                return Event::Open(Page::editor(Some(draft), b));
            }
            return Event::Back;
        }
        if rerun {
            if let Some(pair) = &mut self.pairing {
                pair.editing = false;
                pair.trace = false;
            }
            self.run(s);
            ui.request_repaint();
            s.wake();
        } else if alternate && let Change::Merge { parent, draft } = self.change {
            match s.merge_draft(parent, draft) {
                Ok(change) => {
                    return Event::Change(
                        change,
                        None,
                        "已在原规则保存合并草稿，启用状态和独立草稿未变",
                    );
                }
                Err(e) => self.error = Some(e),
            }
        } else if seen && let Some(request) = proof {
            if alternate && !merge {
                return Event::KeepManual(request);
            }
            if commit {
                if merge {
                    return Event::Change(self.change.clone(), Some(request), self.action(s).1);
                }
                self.enter_merge(s, request);
                if desktop && self.merging() {
                    self.run(s);
                }
                self.show_report = narrow;
                ui.request_repaint();
            }
        }
        Event::Stay
    }
}
