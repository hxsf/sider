use super::*;
use cpui::Rect;

impl Panel {
    pub(super) fn recovery(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        ui.row().w_fill().items_center().gap(10).children(|ui| {
            mark(ui);
            ui.row().w_fill().h(36).drag_window();
            if icon_btn(ui, I::Power, "退出 Cliploom") {
                s.stop()
            }
        });
        line(ui);
        ui.column().fill().center().gap(15).children(|ui| {
            glyph(ui, I::Keyboard, 32., TEAL);
            ui.text("面板入口已失效").text_size(22).font_bold();
            ui.text(if s.stalled() {
                "系统写入尚未返回。可查看历史或退出，请勿重复提交。"
            } else if s.recording == Recording::On {
                "仍在记录。历史已隐藏，请先恢复快捷键或打开面板。"
            } else {
                "当前没有可用的托盘或快捷键，历史内容不会自动显示。"
            })
            .w_fill()
            .text_color(MUTED);
        });
        ui.row().w_fill().gap(10).items_center().children(|ui| {
            ui.spacer();
            if ui.button("打开面板").outline().clicked() {
                s.open(Invocation::default())
            }
            if ui
                .button("重新绑定快捷键")
                .primary()
                .disabled(s.busy())
                .clicked()
            {
                s.show_settings()
            }
        });
    }
    pub(super) fn welcome(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32) {
        let short = ui.window_size().1 < 352.;
        ui.row()
            .w_fill()
            .h(38)
            .gap(10)
            .items_center()
            .children(|ui| {
                mark(ui);
                if w > 600. {
                    chip(ui, "本地剪贴板", MUTED, WASH)
                }
                ui.row().w_fill().h(36).drag_window();
                if w > 580. {
                    glyph(ui, I::Lock, 15., MUTED);
                    hint(ui, "记录未开启")
                }
                self.top_buttons(ui, s);
            });
        line(ui);
        ui.row().fill().gap(24).items_center().children(|ui| {
            ui.column()
                .w_fill()
                .gap(if short { 8 } else { 13 })
                .px(if w > 950. { 16 } else { 4 })
                .children(|ui| {
                    ui.text(if !s.has_platform() {
                        "当前桌面仅可试用示例"
                    } else if s.mask_reset_required() {
                        "重新设置遮盖词后可开启记录"
                    } else {
                        "从下一次复制开始记录"
                    })
                    .text_size(if w > 820. && !short { 27 } else { 22 })
                    .font_bold();
                    ui.text(if !s.has_platform() {
                        "未连接系统剪贴板。你可以使用内置示例，或点击电源图标退出。"
                    } else if !s.can_hide() {
                        "托盘与快捷键不可用。可在偏好设置重新绑定面板键，或点电源图标退出。"
                    } else if w < 500. {
                        "仅记录开启后的新复制，不补录旧内容。"
                    } else {
                        "随时找回刚复制的文字和链接。不会补录开启前的内容。"
                    })
                    .text_size(15)
                    .line_height(23)
                    .text_color(MUTED)
                    .w_fill();
                    ui.column()
                        .w_fill()
                        .gap(if short { 5 } else { 9 })
                        .children(|ui| {
                            detail(ui, I::History, "内存最多保留 24 条、共 8 MiB，退出即清空");
                            detail(ui, I::ShieldCheck, "跳过已识别的敏感内容，可设置排除应用");
                            detail(ui, I::Keyboard, "保留系统粘贴快捷键，默认只复制");
                            #[cfg(target_os = "windows")]
                            detail(ui, I::Cpu, "读取时短暂启动采集进程，超时自动暂停");
                        });
                });
            if w > 840. {
                ui.column()
                    .w((w * 0.38).floor())
                    .h_fill()
                    .center()
                    .gap(8)
                    .rounded(14)
                    .bg(Color::hex(0xe9f4ef))
                    .children(|ui| {
                        if !short {
                            illustration(ui);
                        }
                        ui.text(chord(s.panel_key)).font_semibold().text_size(18);
                        hint(
                            ui,
                            if s.panel_key.is_some() {
                                "随时呼出或收起面板"
                            } else {
                                "前往偏好设置绑定面板快捷键"
                            },
                        );
                    });
            }
        });
        line(ui);
        ui.row()
            .w_fill()
            .h(42)
            .gap(12)
            .items_center()
            .children(|ui| {
                if w >= 510.
                    && ui
                        .button(if s.can_hide() {
                            "暂不开启"
                        } else {
                            "退出"
                        })
                        .ghost()
                        .clicked()
                {
                    if s.can_hide() { self.hide(s) } else { s.stop() }
                }
                ui.spacer();
                if ui.button("试用示例").outline().icon(I::Layers).clicked() {
                    s.show_demo()
                }
                if ui
                    .button(if s.mask_reset_required() {
                        "设置遮盖"
                    } else {
                        "开启本次记录"
                    })
                    .primary()
                    .icon(I::ArrowRight)
                    .disabled(!s.has_platform())
                    .clicked()
                {
                    s.set_recording(Recording::On)
                }
            });
    }
}

fn detail(ui: &mut Ui<'_>, icon: I, txt: &str) {
    ui.row().w_fill().items_center().gap(10).children(|ui| {
        glyph(ui, icon, 17., TEAL);
        ui.text(txt).text_size(14).w_fill().line_clamp(2);
    });
}

/// Tiny original vector illustration. No external image decode or GPU context.
fn illustration(ui: &mut Ui<'_>) {
    ui.canvas(250, 111).pointer_events_none().paint(|p| {
        let r = Rect::new;
        let mint = Color::hex(0x90c9b8);
        let dark = Color::hex(0x114d46);
        let paper = Color::hex(0xfcfefc);
        let orange = Color::hex(0xffb56b);
        p.rounded(r(33., 90., 188., 9.), 5., Color::hex(0xd8ebe3));
        p.rounded(r(29., 22., 73., 60.), 10., mint);
        p.rounded(r(39., 32., 21., 20.), 6., paper);
        p.icon(I::Link, r(42., 35., 15., 15.), TEAL);
        p.rounded(r(39., 61., 44., 4.), 2., paper);
        p.rounded(r(39., 70., 23., 4.), 2., paper);
        p.rounded(r(153., 29., 69., 58.), 10., dark);
        p.icon(I::Braces, r(182., 44., 27., 27.), WHITE);
        p.rounded(r(83., 12., 91., 83.), 11., TEAL);
        p.rounded(r(91., 20., 75., 67.), 7., paper);
        p.rounded(r(109., 5., 39., 20.), 6., dark);
        p.rounded(r(119., 12., 19., 4.), 2., mint);
        p.rounded(r(102., 35., 37., 5.), 3., TEAL);
        for (y, w) in [(48., 49.), (58., 45.), (68., 27.)] {
            p.rounded(r(102., y, w, 4.), 2., Color::hex(0xc2dad1));
        }
        p.rounded(r(145., 64., 34., 34.), 17., orange);
        p.line((154., 81.), (160., 87.), 3., dark);
        p.line((160., 87.), (170., 75.), 3., dark);
        p.icon(I::Sparkle, r(208., 2., 20., 20.), TEAL);
        p.icon(I::Sparkle, r(10., 70., 13., 13.), TEAL);
    });
}
