//! U02/U19. A single window with a persistent action rail and a separate,
//! scrollable comparison. All decisions still use the live preview identity.
use super::*;
use crate::ui::cards;

impl Panel {
    pub(super) fn desktop_actions(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        w: f32,
        ime: bool,
        bypass: bool,
    ) {
        let Some(p) = s.preview() else { return };
        let Some(row) = s.selected_row().cloned() else {
            return;
        };
        let tall = ui.window_size().1 >= 525.;
        let short = ui.window_size().1 < SHORT_DESKTOP;
        let (rail_padding, rail_gap, body_gap) = if tall {
            (21, 12, 16)
        } else if short {
            (7, 3, 7)
        } else {
            (13, 7, 9)
        };
        let rail = (w * if p.automatic { 0.374 } else { 0.254 })
            .floor()
            .max(240.);
        let inset = if tall { 32. } else { 20. };
        let body = w - rail - 1. - 2. * inset;
        let active = !s.busy() && s.selected.ready() == Some(p.view);
        let editable = active && !p.frozen;
        let can_toggle = p.has_steps() && editable;
        let skipped = p.bypass;
        let mut edit = None;
        let Some(data) = row.inline() else {
            return;
        };
        let text = data.text.as_str();
        let source = source_label(s, &row);
        let category = match cards::classify(text).0 {
            cards::Kind::Link => "链接",
            cards::Kind::Json => "JSON",
            cards::Kind::Markdown => "Markdown",
            _ if s.is_draft() => "临时副本",
            _ if row.protected => "脱敏内容",
            _ if row.has_html() => "富文本",
            _ => "文本",
        };
        let mut context = if p.automatic {
            format!("{}    /    {category}", cards::source(&row))
        } else {
            category.to_owned()
        };
        if let Some(target) = s.target_name().filter(|_| !p.damaged_json_text()) {
            context.push_str("    /    目标 ");
            context.push_str(&cards::app_caption(target, 24));
        } else if !s.demo {
            context.push_str("    /    仅复制");
        }
        ui.row()
            .h(if tall { 64 } else { 52 })
            .px(22)
            .w_fill()
            .gap(10)
            .items_center()
            .children(|ui| {
                ui.image(logo()).size(30, 30);
                ui.text(if s.demo {
                    "示例动作"
                } else {
                    "动作与预览"
                })
                .font_bold()
                .text_size(19);
                ui.row().h(34).w_fill().drag_window();
                ui.text(context)
                    .text_size(14)
                    .font_medium()
                    .text_color(MUTED);
            });
        line(ui);
        let mut searching = self.editing || ime;
        ui.row().fill().children(|ui| {
            ui.column()
                .w(rail)
                .h_fill()
                .px(if tall { 22 } else { 16 })
                .py(rail_padding)
                .gap(rail_gap)
                .children(|ui| {
                    if s.rich_output()
                        && let Some(p) = s.preview()
                    {
                        output::saved_steps(ui, p);
                        if ui
                            .button("返回卡片")
                            .aria_label("返回")
                            .w_fill()
                            .outline()
                            .clicked()
                        {
                            edit = Some(Edit::Back);
                        }
                        if bypass && can_toggle && !ime {
                            edit = Some(Edit::Bypass(false));
                        }
                        return;
                    }
                    let q = ui
                        .text_input(&mut self.action_query)
                        .placeholder("搜索动作")
                        .aria_label("搜索动作")
                        .icon(I::Search)
                        .clearable()
                        .max_length(80)
                        .w_fill()
                        .disabled(s.busy());
                    let q = (if short { q.small() } else { q }).response();
                    self.editing = q.focused();
                    searching |= self.editing || q.changed() || q.submitted();
                    if !ime && !s.busy() && ui.shortcut_pressed(Shortcut::command('f')) {
                        ui.focus(&q);
                        searching = true;
                    }
                    if bypass && !searching && can_toggle {
                        edit = Some(Edit::Bypass(!skipped));
                    }
                    let mut rail_theme = ui.theme();
                    if short {
                        rail_theme.control_height = rail_theme.control_height_sm;
                    }
                    ui.with_theme(rail_theme, |ui| {
                        menu::draw(ui, s, &self.action_query, tall, &mut edit)
                    });
                });
            ui.column().w(1).h_fill().bg(STROKE);
            ui.column().px(inset).fill().gap(body_gap).children(|ui| {
                ui.row().h(if tall { 4 } else { 1 });
                let Some(p) = s.preview() else { return };
                document::draw(ui, s, text, source, editable, tall, &mut edit);
                line(ui);
                if edit.is_some() {
                    return;
                }
                let presented = (editable && p.ready()).then_some(p.view);
                self.action_footer(ui, s, body, searching, tall, &mut edit);
                if self.fill.is_none() {
                    self.presented_action = presented;
                }
            });
        });
        if let Some(change) = edit {
            self.apply_edit(ui, s, change);
        }
    }

    pub(in crate::ui) fn action_template_button(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        enabled: bool,
    ) -> bool {
        let Some(p) = s.preview() else { return false };
        if ui.window_size().0 < 1000.
            || p.automatic
            || p.frozen
            || p.bypass
            || s.demo
            || p.steps.last() != Some(&Action::CleanLink)
        {
            return false;
        }
        if ui
            .button("套用模板")
            .aria_label("从处理结果套用模板")
            .outline()
            .w(140)
            .disabled(!enabled || s.mask_reset_required() || s.updating_templates())
            .clicked()
        {
            self.open_fill(ui, s);
            return true;
        }
        false
    }

    fn action_footer(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        width: f32,
        typing: bool,
        tall: bool,
        edit: &mut Option<Edit>,
    ) {
        if self.review_footer(ui, s, false, typing) {
            return;
        }
        let Some(p) = s.preview() else { return };
        let ready = !s.busy() && p.ready() && s.selected.ready() == Some(p.view);
        let message = s.message.or_else(|| s.library_note()).unwrap_or(if s.demo {
            "仅演示 · 不改动系统剪贴板"
        } else if s.rich_output() {
            "复制 HTML 和纯文本，不发送按键。"
        } else if s.transient_output() {
            "仅本次使用，不会另存到历史。"
        } else if p.bypass {
            "仅跳过本次，隐私保护仍生效。"
        } else if p.frozen {
            "目标已释放，仅可复制。"
        } else {
            "历史记录不变。"
        });
        ui.row()
            .w_fill()
            .h(if tall { 64 } else { 49 })
            .gap(12)
            .items_center()
            .children(|ui| {
                ui.text(message)
                    .w_fill()
                    .truncate()
                    .tooltip(message)
                    .text_size(14)
                    .text_color(MUTED);
                self.actions(
                    ui,
                    s,
                    ready,
                    if width < 615. {
                        768.
                    } else {
                        ui.window_size().0
                    },
                );
            });
        if edit.is_none()
            && self.fill.is_none()
            && !typing
            && s.screen == Screen::Preview
            && !s.busy()
            && ui.window_focused()
        {
            if ui.key_pressed(Key::Space) {
                *edit = Some(Edit::Back);
            } else if ready
                && ui.key_pressed(Key::Enter)
                && self.presented_action == s.selected.ready()
                && s.target_available()
                && s.anchor_ready()
            {
                Self::submit(s, Intent::Paste);
            }
        }
    }
}
