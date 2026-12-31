//! U32 offers a choice only for a reviewed stop. U33 starts a separate trial
//! at the parent's slot, with the same independent sample and no field values.
use super::*;
use cliploom::rules::conditions::{Field, kind_label};

impl Lab {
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

    pub(super) fn describe_merge(&self, ui: &mut Ui<'_>, s: &State) {
        let Change::Merge { parent, draft } = self.change else {
            return;
        };
        let Some(b) = s.rules().record(draft).and_then(|r| r.draft.as_ref()) else {
            return;
        };
        ui.text(format!(
            "在「{}」v{} 的结果上追加一次「{}」",
            self.name, parent.revision, b.name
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
}
