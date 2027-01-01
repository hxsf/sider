//! A fill is one invocation, never a saved definition. The draft step shares
//! the preview worker and cannot be submitted before explicit confirmation.
use super::*;
use crate::{
    rules::{Pin, plan},
    storage::{Command, Edit},
    template::{
        self, Fill,
        catalog::{Catalog, Change, Definition},
    },
    transform::{Action, Instruction, MAX_STEPS},
};

impl<H: Host> Session<H> {
    pub fn updating_templates(&self) -> bool {
        self.local.template_change.is_some()
    }
    pub fn templates(&self) -> &Catalog {
        &self.templates
    }
    pub fn session_date(&self) -> &str {
        &self.date
    }
    pub fn template_choices(&self) -> Vec<Arc<Definition>> {
        if self.screen == Screen::Preview
            && let Some(missing) = self.preview().and_then(|p| p.missing.as_ref())
        {
            return plan::definition(missing.pin, &self.templates)
                .into_iter()
                .collect();
        }
        let mut items = template::builtins();
        if !self.demo && !self.locked && !self.updating_templates() {
            items.extend(self.templates.current());
            if self.screen == Screen::Preview
                && let Some(pin) = self.manual_template_pin()
                && !items
                    .iter()
                    .any(|d| d.id == pin.id && d.revision == pin.revision)
                && let Some(old) = plan::definition(pin, &self.templates)
            {
                items.push(old);
            }
        }
        items
    }
    fn manual_definition(&self, id: u64, revision: u64) -> Option<Arc<Definition>> {
        let pin = Pin { id, revision };
        if id == 0 || self.manual_template_pin() == Some(pin) {
            plan::definition(pin, &self.templates)
        } else {
            self.templates.latest(id).filter(|d| d.revision == revision)
        }
    }
    pub fn change_template(&mut self, change: Change) -> Result<(), &'static str> {
        if !self.visible
            || self.quit
            || self.locked
            || self.demo
            || self.busy()
            || self.screen != Screen::Settings
            || self.storage_busy()
            || self.is_saving()
        {
            return Err("请在设置中等待当前操作完成");
        }
        if change
            .delete_id()
            .is_some_and(|id| self.rules().uses_template(id))
        {
            return Err("有规则草稿或已发布版本正在引用此模板，请先移除引用");
        }
        self.discard_simulation();
        let mut candidate = self.templates.clone();
        candidate.apply(change.clone())?;
        if change.delete_id().is_some() {
            self.automation.last = None;
        }
        self.release_target();
        if self.is_saved() {
            self.enqueue(
                Command::Edit(Edit::Template(change, self.epoch().lease())),
                false,
            );
            if self.library_blocked() {
                return Err("未能保存模板");
            }
        } else {
            self.templates = candidate;
        }
        self.wake();
        Ok(())
    }
    pub fn trying_template(&self) -> bool {
        self.actions.trying
    }
    pub fn try_template(
        &mut self,
        id: u64,
        revision: u64,
        values: &[Option<String>],
    ) -> Result<(), &'static str> {
        if self.updating_templates() {
            return Err("模板正在更新，请稍后重选");
        }
        if !self.can_transform() || self.demo || self.mask_reset_required || self.storage_busy() {
            return Err("请先打开有效的预览");
        }
        let required = self
            .actions
            .filling_rule
            .clone()
            .or_else(|| self.preview()?.missing.clone());
        if let Some(missing) = required {
            if missing.pin.id != id
                || missing.pin.revision != revision
                || values.len() != missing.fields.len()
                || values.iter().flatten().any(|v| v.len() > 4096)
            {
                self.cancel_template();
                return Err("这一步的模板字段已变化，请重新填写");
            }
            let auto = self
                .actions
                .auto
                .as_mut()
                .ok_or("原目标已变化，请重新呼出")?;
            auto.input
                .answers
                .resize_with(missing.slot + 1, Default::default);
            auto.input.answers[missing.slot] = crate::rules::execute::Answer {
                invocation: Some(missing.invocation.clone()),
                values: values.to_vec(),
            };
            self.actions.trying = true;
            self.actions.filling_rule = Some(missing);
            self.rebuild_preview(false);
            return Ok(());
        }
        if !self.trying_template() {
            if self.preview().is_none_or(|p| !p.ready() || p.bypass) {
                return Err("请先核对上一步结果");
            }
            if self.actions.plan.len() >= MAX_STEPS {
                return Err("本次最多 16 个动作");
            }
        }
        let definition = (|| {
            let definition = self
                .manual_definition(id, revision)
                .ok_or("模板已更新，请重新选择")?;
            let pattern = template::pattern::parse(&definition.body)?;
            if values.len() != pattern.fields().len()
                || values.iter().flatten().any(|v| v.len() > 4096)
            {
                return Err("请检查字段数量与长度");
            }
            Ok(definition)
        })();
        let definition = match definition {
            Ok(definition) => definition,
            Err(e) => {
                // Retire a valid earlier fill even when the new values are
                // rejected before a replacement job can be queued.
                self.cancel_template();
                return Err(e);
            }
        };
        if self.actions.trying {
            self.actions.plan.pop();
        }
        self.actions.trying = true;
        self.actions.plan.push(Instruction {
            action: Action::Template,
            keep: vec![],
            template: Some(Arc::new(Fill {
                definition,
                date: self.date.clone(),
                values: values.to_vec(),
            })),
        });
        self.rebuild_preview(false);
        Ok(())
    }
    pub fn cancel_template(&mut self) {
        if !self.actions.trying {
            return;
        }
        self.actions.trying = false;
        if let Some(m) = self.actions.filling_rule.take() {
            if let Some(auto) = self.actions.auto.as_mut() {
                auto.input.answers.truncate(m.slot)
            }
        } else {
            self.actions.plan.pop();
        }
        self.rebuild_preview(false);
    }
    pub fn next_rule_field(&self) -> bool {
        self.actions.filling_rule.as_ref().is_some_and(|active| {
            self.preview().is_some_and(|p| {
                !p.pending && p.missing.as_ref().is_some_and(|m| m.slot > active.slot)
            })
        })
    }
    pub fn confirm_template(&mut self) -> Result<(), &'static str> {
        if !self.actions.trying
            || !self.can_transform()
            || (self.preview().is_none_or(|p| !p.ready()) && !self.next_rule_field())
        {
            return Err("请先填写完整并核对结果");
        }
        if self.actions.filling_rule.is_none() {
            let d = self
                .actions
                .plan
                .last()
                .and_then(|s| s.template.as_ref())
                .map(|f| &f.definition)
                .ok_or("请重新选择模板")?;
            if self.updating_templates()
                || self.manual_definition(d.id, d.revision).as_ref() != Some(d)
            {
                self.cancel_template();
                return Err("模板已变化，请重新选择");
            }
        }
        self.actions.filling_rule = None;
        self.actions.trying = false;
        let next = self.serial();
        self.selected.select(self.selected.entry());
        let p = self.actions.shown.as_mut().unwrap();
        p.view = self.selected.ready().unwrap();
        p.request = next;
        self.wake();
        Ok(())
    }
}
