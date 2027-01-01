//! A fresh, target-free control page. No previous preview, field, hotkey
//! confirmation, or clipboard generation belongs to this state.
use super::*;

impl Panel {
    pub(super) fn stopped(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, h: f32) {
        let compact = w < 450. || h < 340.;
        let settling = s.settling_stop();
        let mask = s.mask_reset_required();
        ui.column()
            .fill()
            .bg(WHITE)
            .border(1, STROKE)
            .rounded(WINDOW_RADIUS)
            .px(if compact { 16 } else { 26 })
            .py(if compact { 12 } else { 20 })
            .gap(if compact { 10 } else { 16 })
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(34)
                    .items_center()
                    .gap(8)
                    .children(|ui| {
                        mark(ui);
                        ui.row().w_fill().h(32).drag_window();
                        self.top_buttons(ui, s);
                    });
                if !s.visible || s.screen != Screen::Cards || s.quit {
                    return;
                }
                line(ui);
                ui.scroll()
                    .fill()
                    .gap(if compact { 8 } else { 12 })
                    .children(|ui| {
                        ui.row().w_fill().items_center().gap(9).children(|ui| {
                            glyph(ui, I::ShieldCheck, 24., TEAL);
                            ui.text(if settling {
                                "正在全部停止…"
                            } else {
                                "已全部停止"
                            })
                            .font_bold()
                            .text_size(if compact { 20 } else { 24 });
                        });
                        ui.text(if settling {
                            "已停止新的读写，正在等待之前的操作和设置保存完成。"
                        } else {
                            "已停止读写剪贴板。恢复后从下次复制开始，发送、增强和回写需另行开启。"
                        })
                        .w_fill()
                        .text_color(MUTED)
                        .text_size(14)
                        .line_height(21);
                        ui.text(if s.is_saved() {
                            format!(
                                "本机保留 {} 条记录，其中 {} 条收藏。",
                                s.count(),
                                s.saved_count()
                            )
                        } else {
                            format!("本次保留 {} 条记录，锁屏或退出时清空。", s.count())
                        })
                        .text_color(TEAL)
                        .text_size(14)
                        .w_fill();
                        if let Some(note) = s.library_note().or(s.message) {
                            ui.text(note).w_fill().text_size(13).text_color(WARN);
                        } else if !mask {
                            ui.text("只想手动使用历史？切到暂停记录，自动采集仍关闭。")
                                .w_fill()
                                .text_size(13)
                                .text_color(MUTED);
                        }
                    });
                ui.row()
                    .w_fill()
                    .h(38)
                    .gap(if compact { 6 } else { 10 })
                    .items_center()
                    .children(|ui| {
                        if ui
                            .button(if compact { "资料库" } else { "管理历史" })
                            .aria_label("管理历史")
                            .small()
                            .outline()
                            .disabled(settling)
                            .clicked()
                        {
                            s.open_archive();
                            return;
                        }
                        ui.spacer();
                        if mask {
                            if ui
                                .button("核对遮盖设置")
                                .primary()
                                .small()
                                .disabled(settling)
                                .clicked()
                            {
                                self.open_preferences(ui, s, 1);
                            }
                            return;
                        }
                        if ui
                            .button("切到暂停记录")
                            .outline()
                            .small()
                            .disabled(settling)
                            .clicked()
                        {
                            s.set_recording(Recording::Paused);
                            return;
                        }
                        if ui
                            .button("恢复记录")
                            .primary()
                            .small()
                            .disabled(settling)
                            .clicked()
                        {
                            s.set_recording(Recording::On);
                        }
                    });
            });
    }
}
