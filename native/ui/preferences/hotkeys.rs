//! U20 uses a full-width comparison of the two launch gestures.
//! Shortcut changes have their own save action in the recording view.
use super::*;

pub(in crate::ui) fn full(w: f32, h: f32, tab: u8) -> bool {
    tab == 0 && w >= 850. && h >= 490.
}

fn keycaps(ui: &mut Ui<'_>, key: Option<Hotkey>, width: f32) {
    ui.row()
        .w(width)
        .h(60)
        .gap(7)
        .rounded(10)
        .bg(WASH)
        .border(1, STROKE)
        .center()
        .children(|ui| {
            let Some(key) = key else {
                ui.text("未设置")
                    .font_medium()
                    .text_color(MUTED)
                    .text_size(15);
                return;
            };
            let parts = key.display_parts();
            let compact = parts.len() > 3 || width < 238.;
            for (i, part) in parts.iter().enumerate() {
                if i > 0 && !compact {
                    ui.text("+").font_medium().text_size(15).text_color(MUTED);
                }
                let size = if compact {
                    30.
                } else if part.chars().count() > 1 {
                    56.
                } else {
                    38.
                };
                ui.row()
                    .min_w(size)
                    .px(if compact { 6 } else { 10 })
                    .h(37)
                    .bg(WHITE)
                    .rounded(8)
                    .center()
                    .border(1, Color::hex(0xc2d3cc))
                    .shadow(2, 1, PINE.alpha(0.055))
                    .children(|ui| {
                        ui.text(part)
                            .font_semibold()
                            .text_color(INK)
                            .text_size(if compact {
                                14
                            } else if cfg!(target_os = "macos") {
                                18
                            } else {
                                16
                            });
                    });
            }
        });
}

impl Panel {
    pub(super) fn shortcut_settings(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32) {
        let mac = cfg!(target_os = "macos");
        let short = ui.window_size().1 < 550.;
        let side = if w < 950. { 26 } else { 38 };
        let platform = if mac {
            "macOS"
        } else if cfg!(windows) {
            "Windows"
        } else {
            "Linux"
        };
        ui.row()
            .w_fill()
            .px(22)
            .h(if short { 54 } else { 63 })
            .items_center()
            .gap(12)
            .children(|ui| {
                ui.image(logo()).size(29, 29);
                ui.text("快捷键设置").font_bold().text_size(19);
                ui.row().w_fill().h_fill().drag_window();
                ui.text(format!("{platform}    /    此设备"))
                    .text_color(MUTED)
                    .font_medium()
                    .text_size(14);
            });
        line(ui);
        ui.column()
            .fill()
            .px(side)
            .pt(if short { 16 } else { 31 })
            .pb(if short { 14 } else { 31 })
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .gap(22)
                    .h(35)
                    .items_center()
                    .children(|ui| {
                        ui.text("选择你的操作入口").text_size(23).font_bold();
                        chip(
                            ui,
                            if s.is_saved() {
                                "本机历史"
                            } else {
                                "本机设置"
                            },
                            TEAL,
                            PALE,
                        );
                    });
                let note = s
                    .panel_shortcut_note()
                    .or(s.message)
                    .unwrap_or("直接增强可不设置。录制时可清除绑定，注册新键失败时保留旧键。");
                ui.row()
                    .w_fill()
                    .h(if short { 39 } else { 58 })
                    .items_center()
                    .children(|ui| {
                        ui.text(note)
                            .w_fill()
                            .line_clamp(2)
                            .text_size(15)
                            .text_color(if s.panel_shortcut_note().is_some() {
                                WARN
                            } else if s.message.is_some() {
                                TEAL
                            } else {
                                MUTED
                            });
                    });
                let direct_help = if cfg!(target_os = "linux") {
                    "此系统暂不支持直接增强"
                } else if !s.can_configure_direct() {
                    "先开始记录，再允许发送按键"
                } else if !s.send_enabled {
                    "勾选「允许发送按键」后即可录制"
                } else if !s.can_send() {
                    if cfg!(target_os = "macos") {
                        "在系统设置中核对 Cliploom，再从目标窗口呼出"
                    } else {
                        "请在系统能力中查看发送状态"
                    }
                } else if s.recording == Recording::Paused {
                    "暂停时每次先询问，继续记录时解绑此键"
                } else {
                    "仅处理当前剪贴板，不取上一条历史"
                };
                for (which, name, help) in [
                    (
                        Binding::Panel,
                        "呼出底部面板",
                        "浏览历史、搜索、编辑和套用模板",
                    ),
                    (Binding::Direct, "直接增强粘贴", direct_help),
                ] {
                    let panel = which == Binding::Panel;
                    let active = s.can_configure_direct();
                    let capable = s.has_platform() && !cfg!(target_os = "linux");
                    line(ui);
                    ui.row()
                        .w_fill()
                        .h(if short { 85 } else { 105 })
                        .gap(if w < 950. { 14 } else { 22 })
                        .items_center()
                        .children(|ui| {
                            ui.column().w_fill().gap(9).children(|ui| {
                                ui.text(name).font_bold().text_size(18);
                                ui.text(help)
                                    .text_color(MUTED)
                                    .text_size(14)
                                    .w_fill()
                                    .line_clamp(2);
                            });
                            if !panel {
                                let mut send = s.send_enabled;
                                if ui
                                    .checkbox(&mut send, "允许发送按键")
                                    .disabled(!capable || !active && !s.send_enabled || s.busy())
                                    .tooltip("仅在本次运行启用。关闭后只能复制。")
                                    .changed()
                                {
                                    s.set_send(send);
                                }
                            }
                            let key = if panel { s.panel_key } else { s.direct_key };
                            let available = if panel {
                                s.has_platform()
                            } else {
                                capable && active && s.send_enabled && s.can_send()
                            };
                            let label = if panel {
                                "录制面板快捷键"
                            } else {
                                "录制直接增强快捷键"
                            };
                            keycaps(ui, key, if w < 960. { 212. } else { 282. });
                            let mut style = ui.theme();
                            style.control_height = 42.;
                            style.font_size = 15.;
                            ui.with_theme(style, |ui| {
                                if cfg!(target_os = "macos")
                                    && !panel
                                    && capable
                                    && active
                                    && s.send_enabled
                                    && !available
                                {
                                    if ui
                                        .button("打开系统设置")
                                        .w(if w < 960. { 123 } else { 143 })
                                        .outline()
                                        .disabled(s.busy())
                                        .clicked()
                                    {
                                        s.open_send_settings();
                                    }
                                    return;
                                }
                                if ui
                                    .button(if key.is_none() {
                                        "录制快捷键"
                                    } else if panel {
                                        "重新录制"
                                    } else {
                                        "更改或停用"
                                    })
                                    .aria_label(label)
                                    .w(if w < 960. { 123 } else { 143 })
                                    .outline()
                                    .tooltip(if available {
                                        label
                                    } else if !active {
                                        "先开始记录，再允许发送按键"
                                    } else {
                                        "先开启并确认允许发送按键"
                                    })
                                    .disabled(!available || s.is_saving() || s.busy())
                                    .clicked()
                                {
                                    self.open_recorder(ui, s, which);
                                }
                            });
                        });
                }
                ui.spacer();
                ui.row()
                    .w_fill()
                    .h(if short { 68 } else { 81 })
                    .px(22)
                    .rounded(10)
                    .bg(Color::hex(0xe8f4ef))
                    .items_center()
                    .gap(14)
                    .children(|ui| {
                        ui.column().w_fill().gap(7).children(|ui| {
                            ui.text("系统原生粘贴键")
                                .font_semibold()
                                .text_color(TEAL)
                                .text_size(16);
                            ui.text(if mac {
                                "⌘V 由当前应用处理，Cliploom 不会接管。"
                            } else if cfg!(windows) {
                                "Ctrl+V 和 Win+V 由系统处理，Cliploom 不会接管。"
                            } else {
                                "Ctrl+V 保留系统行为。"
                            })
                            .text_color(INK)
                            .text_size(14);
                        });
                        ui.text("保持系统行为").font_semibold().text_color(TEAL);
                    });
                ui.row().h(if short { 12 } else { 28 });
                let mut buttons = ui.theme();
                buttons.control_height = 42.;
                buttons.font_size = 15.;
                ui.with_theme(buttons, |ui| {
                    ui.row()
                        .w_fill()
                        .h(42)
                        .items_center()
                        .gap(15)
                        .children(|ui| {
                            if ui.button("查看面板示例").w(158).outline().clicked() {
                                s.show_demo();
                                ui.clear_focus();
                            }
                            ui.spacer();
                            if ui.button("全部设置").w(136).outline().clicked() {
                                self.prefs.tab = 4;
                                self.editing = false;
                                s.message = None;
                                ui.clear_focus();
                                ui.request_repaint();
                            }
                            if ui.button("完成").primary().w(168).clicked() {
                                s.open(Invocation::default())
                            }
                        });
                });
            });
    }
}
