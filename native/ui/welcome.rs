use super::*;
use cliploom::platform::Binding;

const SESSION_LIMIT: &str = "最多 24 条、8 MiB，锁屏或退出清空";
const SESSION_HINT: &str = "仅存于内存。锁屏、休眠、切换用户或退出时清空本次历史。";
const RESUME: &str = "本机历史继续记录或保持暂停";
const RULES_ENDED: &str = "锁屏、休眠或切换用户后已清除临时规则，请先检查。";

fn setup_title(s: &State) -> &'static str {
    if s.library_blocked() {
        "本机历史暂不可用"
    } else if !s.has_platform() {
        "当前桌面仅可试用示例"
    } else if s.temporary_rules_ended() && s.mask_reset_required() {
        "记录已关闭，请先重设遮盖词"
    } else if s.temporary_rules_ended() {
        "记录已关闭"
    } else if s.mask_reset_required() {
        "重新设置遮盖词后可开启记录"
    } else {
        "从下一次复制开始记录"
    }
}

impl Panel {
    pub(super) fn loading(ui: &mut Ui<'_>, s: &mut State) {
        ui.column()
            .fill()
            .bg(WHITE)
            .rounded(WINDOW_RADIUS)
            .border(1, STROKE)
            .p(14)
            .children(|ui| {
                ui.row().w_fill().h(32).items_center().children(|ui| {
                    ui.row().w_fill().h(32).drag_window();
                    if icon_btn(ui, I::Power, "退出 Cliploom") {
                        s.stop()
                    }
                });
                ui.column().fill().center().gap(14).children(|ui| {
                    ui.image(logo()).size(42, 42);
                    ui.text(s.library_note().unwrap_or("正在打开本机历史…"))
                        .font_semibold()
                        .text_size(18);
                });
                ui.row().w_fill().h(32);
            });
    }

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
        let narrow = w < 640.;
        let height = ui.window_size().1;
        let short = height < if narrow { 370. } else { 352. };
        let tall = height >= 420.;
        let local = s.library_available() || s.library_blocked();
        if w >= 900. && height >= 490. {
            self.setup_page(ui, s, w, height);
            return;
        }
        ui.column()
            .w_fill()
            .gap(if short { 4 } else { 9 })
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(32)
                    .items_center()
                    .gap(8)
                    .children(|ui| {
                        ui.image(logo()).size(26, 26);
                        ui.text("欢迎使用 Cliploom")
                            .font_bold()
                            .text_size(if narrow { 15 } else { 17 });
                        ui.row().w_fill().h(32).drag_window();
                        if !narrow {
                            hint(
                                ui,
                                if s.recording == Recording::Paused {
                                    "本地剪贴板管理 · 记录已暂停"
                                } else {
                                    "本地剪贴板管理 · 记录未开启"
                                },
                            );
                        }
                        self.top_buttons(ui, s);
                    });
                line(ui);
            });
        if s.screen != Screen::Start || !s.visible {
            return;
        }

        if narrow {
            // Leave room for both retention choices and the privacy note
            // when it reappears just above the short layout.
            let tight = height < 390. && local;
            ui.column()
                .fill()
                .gap(if tight {
                    3
                } else if short {
                    5
                } else {
                    9
                })
                .children(|ui| {
                    introduction(ui, s, w, short, tight);
                    ui.column()
                        .w_fill()
                        .bg(WASH)
                        .rounded(10)
                        .px(10)
                        .py(if tight { 3 } else { 6 })
                        .gap(if tight { 0 } else { 3 })
                        .children(|ui| {
                            ui.row().w_fill().items_center().gap(8).children(|ui| {
                                ui.text("独立呼出面板")
                                    .font_semibold()
                                    .text_size(13)
                                    .line_height(17);
                                self.binding_control(ui, s, Binding::Panel, s.has_platform(), true);
                            });
                            shortcut_hint(ui, s, true);
                        });
                });
        } else {
            ui.row()
                .fill()
                .gap(if w >= 900. { 36 } else { 18 })
                .children(|ui| {
                    introduction(ui, s, w, short, false);
                    ui.column()
                        .w((w * 0.39).floor().max(242.))
                        .h_fill()
                        .bg(WASH)
                        .rounded(14)
                        .p(if short { 12 } else { 18 })
                        .gap(8)
                        .children(|ui| {
                            if tall {
                                ui.text("呼出快捷面板").text_size(19).font_bold();
                                ui.spacer();
                                ui.row().w_fill().center().children(|ui| {
                                    // Ctrl / Alt / Shift are wider than the macOS symbols.
                                    let large = cfg!(target_os = "macos")
                                        || w >= 850.
                                        || s.panel_key
                                            .is_none_or(|k| k.modifiers().count_ones() == 1);
                                    preferences::binding_caps(ui, s.panel_key, large);
                                });
                                ui.spacer();
                                self.binding_control(ui, s, Binding::Panel, s.has_platform(), true);
                                ui.spacer();
                                shortcut_hint(ui, s, false);
                                return;
                            }
                            ui.row().w_fill().gap(10).items_center().children(|ui| {
                                ui.image(logo()).size(28, 28);
                                ui.text("独立呼出面板").text_size(17).font_bold();
                            });
                            if w >= 900. && chord(s.panel_key).chars().count() <= 12 {
                                ui.row().w_fill().gap(12).items_center().children(|ui| {
                                    ui.text("设置面板快捷键").font_medium().text_color(MUTED);
                                    self.binding_control(
                                        ui,
                                        s,
                                        Binding::Panel,
                                        s.has_platform(),
                                        true,
                                    );
                                });
                            } else {
                                self.binding_control(ui, s, Binding::Panel, s.has_platform(), true);
                            }
                            ui.spacer();
                            shortcut_hint(ui, s, false);
                            ui.spacer();
                        });
                });
        }

        if !narrow || !short {
            let note = if s.library_blocked() {
                "可先试用示例或临时编辑。这两种方式都不读写系统剪贴板。"
            } else if let Some(note) = s.library_note() {
                note
            } else if narrow {
                "记录可能包含私人信息，可随时暂停或清空。"
            } else if local {
                "收藏免于普通清理，仍占用容量。可随时暂停或清空。试用示例不读写剪贴板。"
            } else if cfg!(windows) {
                "可随时暂停或清空历史。读取时短暂启动采集进程，超时自动暂停。试用示例不读写剪贴板。"
            } else {
                "记录可能包含私人信息，可随时暂停或清空。试用示例不读写剪贴板。"
            };
            ui.text(note)
                .w_fill()
                .text_color(if s.library_blocked() { WARN } else { MUTED })
                .text_size(13)
                .line_height(17);
        }
        self.setup_actions(ui, s, w, short, false);
    }

    fn setup_actions(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        w: f32,
        short: bool,
        desktop: bool,
    ) {
        let narrow = w < 640.;
        let local = s.library_available() || s.library_blocked();
        let compact_actions = w < 485. && local;
        let top_gap = if desktop {
            (ui.window_size().1 * 0.046).min(28.)
        } else if short {
            6.
        } else {
            11.
        };
        ui.column().w_fill().gap(top_gap).children(|ui| {
            line(ui);
            let small = narrow || short;
            ui.row()
                .w_fill()
                .items_center()
                .gap(if desktop {
                    15
                } else if narrow {
                    6
                } else {
                    12
                })
                .children(|ui| {
                    let action = if s.can_hide() {
                        "暂不开启"
                    } else {
                        "退出"
                    };
                    let later = ui
                        .button(if compact_actions && s.can_hide() {
                            "稍后"
                        } else {
                            action
                        })
                        .aria_label(action)
                        .outline();
                    if setup_clicked(
                        later,
                        small,
                        if compact_actions { 53 } else { 78 },
                        if desktop { 142 } else { 112 },
                    ) {
                        if s.can_hide() {
                            self.hide(s)
                        } else {
                            s.stop()
                        }
                        return;
                    }
                    ui.spacer();
                    let demo = ui
                        .button(if compact_actions {
                            "示例"
                        } else if desktop {
                            "用示例试试"
                        } else {
                            "试用示例"
                        })
                        .aria_label("试用示例")
                        .outline();
                    if setup_clicked(
                        demo,
                        small,
                        if compact_actions { 53 } else { 86 },
                        if desktop { 143 } else { 112 },
                    ) {
                        s.show_demo();
                        if s.screen == Screen::Demo
                            && (s.recording == Recording::Off || s.library_blocked())
                        {
                            self.first_example_scope = Some(s.scope);
                        }
                        return;
                    }
                    let mask = s.mask_reset_required();
                    let scratch = s.library_blocked();
                    let memory_label = if scratch {
                        "临时编辑"
                    } else if mask {
                        "设置遮盖"
                    } else {
                        "开启本次记录"
                    };
                    let memory_hint = if scratch {
                        "只可键入，关闭即清空，不读写剪贴板或历史"
                    } else if mask {
                        "请先重新设置遮盖词或明确停用遮盖"
                    } else {
                        SESSION_HINT
                    };
                    let memory = ui
                        .button(if compact_actions && !mask && !scratch {
                            "仅本次"
                        } else {
                            memory_label
                        })
                        .aria_label(memory_label)
                        .aria_description(memory_hint)
                        .tooltip(memory_hint)
                        .disabled(s.is_saving() || s.busy() || !s.has_platform() && !scratch);
                    let memory = if local && !mask {
                        memory.outline()
                    } else {
                        memory.primary()
                    };
                    if setup_clicked(
                        memory,
                        small,
                        if compact_actions { 78 } else { 112 },
                        if desktop && !local { 169 } else { 144 },
                    ) {
                        if scratch {
                            self.open_scratch(ui, s);
                        } else {
                            s.set_recording(Recording::On);
                        }
                        return;
                    }
                    if local && (!mask || s.library_blocked()) {
                        let retry = s.library_blocked();
                        let label = if retry {
                            "重试本机历史"
                        } else {
                            "在本机保留历史"
                        };
                        let short_label = if retry {
                            "重试历史"
                        } else {
                            "本机保留"
                        };
                        let b = ui
                            .button(if compact_actions { short_label } else { label })
                            .aria_label(label)
                            .aria_description(if retry {
                                "重新打开本机历史"
                            } else {
                                "正常重启应用后，本机历史继续记录或保持暂停"
                            })
                            .primary()
                            .disabled(s.is_saving() || !s.has_platform() || !s.library_available());
                        if setup_clicked(
                            b,
                            small,
                            if compact_actions { 94 } else { 128 },
                            if desktop { 169 } else { 158 },
                        ) {
                            if retry {
                                s.retry_library();
                            } else if !s.templates().current().is_empty()
                                || !s.rules().entries.is_empty()
                            {
                                self.open_library(ui, s, library::Page::Enable);
                            } else {
                                s.enable_library();
                            }
                        }
                    }
                });
        });
    }

    pub(super) fn is_first_example(&self, s: &State) -> bool {
        s.screen == Screen::Demo
            && s.demo
            && (s.recording == Recording::Off || s.library_blocked())
            && self.first_example_scope == Some(s.scope)
    }

    // U14 is a static comparison in the same isolated demo session as
    // the example cards. These runs never parse or open a URL.
    pub(super) fn first_example(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32) {
        let height = ui.window_size().1;
        if w >= 900. && height >= 490. {
            self.example_page(ui, s, height);
            return;
        }
        let narrow = w < 640.;
        let short = height < 370.;
        let small = narrow || short;
        ui.column()
            .w_fill()
            .gap(if short { 4 } else { 9 })
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(32)
                    .items_center()
                    .gap(8)
                    .children(|ui| {
                        ui.image(logo()).size(26, 26);
                        ui.text("试用链接清理")
                            .font_bold()
                            .text_size(if narrow { 15 } else { 17 });
                        ui.row().w_fill().h(32).drag_window();
                        hint(
                            ui,
                            if w < 440. {
                                "记录未开启"
                            } else {
                                "示例模式   /   记录未开启"
                            },
                        );
                    });
                line(ui);
            });
        ui.column()
            .fill()
            .gap(if short { 5 } else { 12 })
            .children(|ui| {
                ui.text("试一试，移除分享链接中的跟踪参数")
                    .font_bold()
                    .text_size(if narrow {
                        17
                    } else if short {
                        19
                    } else {
                        22
                    });
                ui.text(if narrow {
                    "固定示例，不读写剪贴板，不向其他应用发键。"
                } else {
                    "这里只展示固定示例。不会处理真实链接、读写系统剪贴板或向其他应用发送按键。"
                })
                .w_fill()
                .text_color(MUTED)
                .text_size(if small { 13 } else { 14 })
                .line_height(if short { 16 } else { 20 });
                example_url(ui, true, narrow, short);
                example_url(ui, false, narrow, short);
                ui.text("示例中移除 1 项，保留 id=42 和 #install。")
                    .font_medium()
                    .text_color(TEAL)
                    .text_size(if narrow { 13 } else { 14 });
            });
        ui.column()
            .w_fill()
            .gap(if short { 6 } else { 11 })
            .children(|ui| {
                line(ui);
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    let cards = ui.button("查看示例卡片").outline();
                    if setup_clicked(cards, small, 116, 144) {
                        self.first_example_scope = None;
                        ui.clear_focus();
                        return;
                    }
                    ui.spacer();
                    let back = ui.button("返回设置").primary();
                    if setup_clicked(back, small, 112, 144) {
                        s.open(Invocation::default());
                    }
                });
            });
    }
}

fn setup_clicked(
    button: cpui::Element<'_, '_, cpui::Button>,
    small: bool,
    compact_width: i32,
    width: i32,
) -> bool {
    if small {
        button.small().w(compact_width).clicked()
    } else {
        button.w(width).clicked()
    }
}

fn example_url(ui: &mut Ui<'_>, before: bool, narrow: bool, short: bool) {
    ui.column()
        .fill()
        .px(if narrow { 10 } else { 18 })
        .rounded(if narrow { 9 } else { 12 })
        .bg(if before { WASH } else { PALE })
        .children(|ui| {
            ui.spacer();
            ui.text(if before {
                "示例输入"
            } else {
                "示例结果"
            })
            .text_size(if short { 12 } else { 13 })
            .font_semibold()
            .text_color(if before { MUTED } else { TEAL });
            ui.row().h(if short { 2 } else { 6 });
            ui.rich_text::<()>(|t| {
                if before {
                    t.text("https://example.com/guide?id=42").mono();
                    t.text("&utm_source=newsletter")
                        .mono()
                        .line_through()
                        .text_color(DANGER)
                        .bg(Color::hex(0xffeadf));
                    t.text("#install").mono();
                } else {
                    t.text("https://example.com/guide?id=42#install").mono();
                }
            })
            .w_fill()
            .text_size(if narrow { 12 } else { 15 })
            .line_height(if narrow { 15 } else { 20 });
            ui.spacer();
        });
}

fn introduction(ui: &mut Ui<'_>, s: &State, w: f32, short: bool, tight: bool) {
    let compact = w < 750.;
    let tall = w >= 640. && ui.window_size().1 >= 420.;
    // Keep the shortcut and decisions reachable if an unusually long
    // diagnostic or scaled font needs more room than the work area.
    ui.scroll()
        .fill()
        .gap(if tall {
            15
        } else if tight {
            2
        } else if short {
            4
        } else {
            8
        })
        .children(|ui| {
            ui.text(setup_title(s))
                .text_size(if tight {
                    18
                } else if compact || short {
                    20
                } else {
                    24
                })
                .line_height(if tight {
                    21
                } else if compact || short {
                    25
                } else {
                    30
                })
                .font_bold();
            ui.text(if s.library_blocked() {
                s.library_note()
                    .unwrap_or("已暂停记录。可以重试或先试用示例。")
            } else if !s.has_platform() {
                "未连接系统剪贴板。可先试用内置示例。"
            } else if s.temporary_rules_ended() {
                RULES_ENDED
            } else if s.library_available() && tall {
                "在本机查找文字和链接，不读取开启前的内容。\n图片需另行开启。试用示例使用内置数据。"
            } else if tall {
                "在本机查找复制过的文字和链接，无需账号。\n仅保留本次记录，不读取开启前的内容。"
            } else if compact {
                "开启前不读剪贴板，示例使用内置数据。"
            } else {
                "仅在本机记录文字和链接。不会读取开启前的内容。"
            })
            .text_size(if compact { 13 } else { 14 })
            .line_height(if short { 17 } else { 21 })
            .text_color(if s.temporary_rules_ended() {
                WARN
            } else {
                MUTED
            })
            .w_fill();
            ui.column().fill().children(|ui| {
                policy_row(ui, "仅本次", SESSION_LIMIT, compact);
                if s.library_available() {
                    policy_row(
                        ui,
                        "本机历史",
                        if compact {
                            "普通项 30 天或 1,000 条，共 64 MiB"
                        } else {
                            "普通项 30 天或 1,000 条，总计 64 MiB"
                        },
                        compact,
                    );
                    if !s.library_blocked() {
                        policy_row(ui, "正常重启", RESUME, compact);
                    }
                }
                policy_row(ui, "敏感内容", "跳过已标记的内容和已排除的应用", compact);
                policy_row(
                    ui,
                    "原生粘贴键",
                    if cfg!(target_os = "macos") {
                        "Command + V 由系统处理"
                    } else {
                        "Ctrl + V 由系统处理"
                    },
                    compact,
                );
            });
        });
}

fn policy_row(ui: &mut Ui<'_>, label: &str, value: &str, compact: bool) {
    line(ui);
    let size = if compact { 13 } else { 14 };
    // Five platform-dependent ascent/descent boxes can otherwise push
    // the controls below a 300-point window. Budget one line per row.
    ui.row()
        .fill()
        .items_center()
        .gap(8)
        .line_height(if compact { 16 } else { 18 })
        .children(|ui| {
            ui.text(label)
                .w(if compact { 76 } else { 108 })
                .text_size(size)
                .text_color(MUTED);
            ui.text(value).w_fill().text_size(size).font_medium();
        });
}

fn shortcut_hint(ui: &mut Ui<'_>, s: &State, narrow: bool) {
    let (w, h) = ui.window_size();
    let desktop = w >= 900. && h >= 490.;
    let updated = matches!(s.message, Some("本次快捷键已更新" | "面板快捷键已更新"));
    let (text, color) = if !s.has_platform() {
        ("当前桌面无法注册快捷键", WARN)
    } else if let Some(message) = s.panel_shortcut_note() {
        (message, WARN)
    } else if let Some(message) = s.message
        && Some(message) != s.library_note()
        && (!updated || s.panel_key.is_some())
    {
        (message, if updated { TEAL } else { WARN })
    } else if s.panel_key.is_none() {
        (
            if !s.tray() {
                "快捷键和托盘均不可用，请先绑定快捷键。"
            } else if cfg!(target_os = "macos") {
                "快捷键未绑定，可从菜单栏打开面板。"
            } else {
                "快捷键未绑定，可从托盘打开面板。"
            },
            WARN,
        )
    } else if desktop {
        (
            if !s.tray() {
                "按一次呼出，再按收起。发送粘贴指令需另行开启。"
            } else if cfg!(target_os = "macos") {
                "若按键已被系统占用，可改用菜单栏入口。发送粘贴指令时再申请必要权限。"
            } else {
                "若按键已被系统占用，可改用托盘入口。发送粘贴指令需另行开启。"
            },
            MUTED,
        )
    } else if narrow {
        ("再按一次收起。默认只复制，不自动粘贴。", MUTED)
    } else {
        (
            "按一次呼出，再按收起。\n默认只复制，自动粘贴需单独开启。",
            MUTED,
        )
    };
    ui.text(text)
        .w_fill()
        .text_size(if desktop {
            14
        } else if narrow {
            12
        } else {
            13
        })
        .line_height(if desktop && h >= 560. { 22 } else { 17 })
        .text_color(color);
}

// U10 and U14 use the same title bar and inset content edges. Compress the
// vertical spaces on a short work area without scaling the action targets.
fn setup_theme(ui: &Ui<'_>) -> Theme {
    Theme {
        font_size: 15.,
        control_height: 40.,
        border_strong: Color::hex(0xd7e1dd),
        ..ui.theme()
    }
}

impl Panel {
    fn setup_header(&mut self, ui: &mut Ui<'_>, s: &mut State, example: bool, scale: f32) {
        ui.row()
            .w_fill()
            .h((64. * scale).round())
            .px(22)
            .gap(11)
            .items_center()
            .children(|ui| {
                ui.image(logo()).size(29, 29);
                ui.text(if example {
                    "试用链接清理"
                } else {
                    "欢迎使用 Cliploom"
                })
                .font_bold()
                .text_size(19);
                ui.row().h(40).w_fill().drag_window();
                if !example {
                    ui.row()
                        .items_center()
                        .gap(2)
                        .children(|ui| self.top_buttons(ui, s));
                    ui.row().w(1).h(17).bg(STROKE);
                }
                ui.text(if example {
                    "示例模式    /    记录未开启"
                } else if s.recording == Recording::Paused {
                    "本地剪贴板管理 · 记录已暂停"
                } else {
                    "本地剪贴板管理"
                })
                .text_size(14)
                .font_medium()
                .text_color(MUTED);
            });
        line(ui);
    }

    fn setup_page(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, h: f32) {
        let scale = (h / 610.).min(1.);
        let space = |n: f32| (n * scale).round();
        ui.with_theme(setup_theme(ui), |ui| {
            self.setup_header(ui,s,false,scale);
            if s.screen != Screen::Start || !s.visible || s.quit { return; }
            ui.column().fill().px(34).children(|ui| {
                ui.row().h(space(31.));
                ui.row().fill().gap((w * 0.042).round()).children(|ui| {
                    setup_description(ui,s,scale);
                    ui.column().w((w * 0.407).round()).h_fill()
                        .bg(WASH).rounded(15).px(if w>=1000. {27} else {22})
                        .children(|ui| {
                            ui.row().h(space(28.));
                            let side = space(43.);
                            ui.row().w_fill().h(side).items_center().children(|ui| {
                                ui.image(logo()).size(side,side);
                                ui.spacer();
                                preferences::binding_caps(ui,s.panel_key,false);
                            });
                            ui.row().h(space(17.));
                            ui.text("独立呼出面板").text_size(20).font_bold().line_height(30);
                            ui.row().h(space(14.));
                            ui.text("试按并设定快捷键").text_color(MUTED).font_medium().text_size(15).line_height(23);
                            ui.row().h(space(21.));
                            let mut style = ui.theme();
                            style.control_height = space(48.).max(40.);
                            ui.with_theme(style, |ui| {
                                if ui.button("设置面板快捷键")
                                    .aria_label("录制面板快捷键").outline().w_fill()
                                    .tooltip(format!("录制面板快捷键 · 当前{}", chord(s.panel_key)))
                                    .disabled(!s.has_platform() || s.busy() || s.is_saving()).clicked()
                                {
                                    self.open_recorder(ui,s,Binding::Panel);
                                }
                            });
                            ui.row().h(space(15.));
                            shortcut_hint(ui,s,false);
                        });

                });
                ui.row().h(space(56.)).w_fill().items_center().children(|ui| {
                    let note = if s.library_blocked() {
                        "可先试用示例或临时编辑。这两种方式都不读写系统剪贴板。"
                    } else if let Some(note) = s.library_note() {
                        note
                    } else if s.library_available() {
                        "正常重启应用后，本机历史继续记录或保持暂停。记录可能包含私人信息，可随时暂停、设置排除应用或清空历史。"
                    } else {
                        "记录可能包含私人信息。可以随时暂停、设置排除应用或清空历史。"
                    };
                    ui.text(note).w_fill().text_size(15).line_height(21).text_color(if s.library_blocked() { WARN } else { MUTED });
                });
                ui.row().h(space(18.));
                self.setup_actions(ui,s,w,false,true);
                ui.row().h(space(38.));
            });
        });
    }

    fn example_page(&mut self, ui: &mut Ui<'_>, s: &mut State, h: f32) {
        let scale = (h / 576.).min(1.06);
        let space = |n: f32| (n * scale).round();
        ui.with_theme(setup_theme(ui), |ui| {
            self.setup_header(ui,s,true,scale.min(1.));
            ui.column().fill().px(35).children(|ui| {
                ui.row().h(space(23.));
                ui.text("试一试，移除分享链接中的跟踪参数").font_bold().text_size(23).line_height(32);
                ui.row().h(space(27.));
                ui.text("你可以看到每一步处理结果。这里不会读取或写入真实剪贴板，也不会向其他应用发送按键。")
                    .text_color(MUTED).text_size(16).line_height(24).w_fill();
                ui.spacer();
                example_card(ui,true,scale);
                ui.row().h(space(18.));
                example_card(ui,false,scale);
                ui.row().h(space(24.));
                ui.text("已在示例中移除 1 项，保留 id=42 和 #install。")
                    .text_size(15).line_height(24).font_medium().text_color(TEAL);
                ui.row().h(space(22.));
                line(ui);
                ui.row().h(space(23.));
                ui.row().w_fill().items_center().children(|ui| {
                    if ui.button("查看示例卡片").ghost().clicked() {
                        self.first_example_scope=None;
                        ui.clear_focus();
                        return;
                    }
                    ui.spacer();
                    if ui.button("返回设置").w(185).primary().clicked() {
                        s.open(Invocation::default());
                    }
                });
                ui.row().h(space(29.));
            });
        });
    }
}

fn setup_description(ui: &mut Ui<'_>, s: &State, scale: f32) {
    let space = |n: f32| (n * scale).round();
    let local = s.library_available();
    ui.column().fill().children(|ui| {
        ui.column().w_fill().h(space(144.)).children(|ui| {
            ui.row().h(space(4.));
            ui.text(setup_title(s)).font_bold().text_size(26).line_height(36);
            ui.row().h(space(17.));
            ui.text(if s.library_blocked() {
                s.library_note().unwrap_or("已暂停记录。可以重试或先试用示例。")
            } else if !s.has_platform() {
                "未连接系统剪贴板。可先试用内置示例。"
            } else if s.temporary_rules_ended() {
                RULES_ENDED
            } else if local {
                "可记录文字、链接和图片。在本机查找与处理内容，不需要账号。开启前的内容不会被读取。图片需另行开启。"
            } else {
                "可记录文字和链接。在本机查找与处理内容，不需要账号。开启前的内容不会被读取。"
            }).text_size(16).line_height(if scale<0.9 {23} else {26})
              .text_color(if s.temporary_rules_ended() { WARN } else { MUTED }).w_fill();
        });
        for (title,value) in [
            Some(("仅本次",SESSION_LIMIT)),
            local.then_some(("本机历史","30 天或 1,000 条，先到为准，共 64 MiB")),
            Some(("敏感内容","跳过敏感标记与已排除的应用")),
            Some(("原生粘贴键","交给系统处理"))
        ].into_iter().flatten() {
            line(ui);
            ui.row().w_fill().h(space(39.)).items_center().children(|ui| {
                ui.text(title).text_size(15).font_medium().text_color(MUTED).w(139);
                ui.text(value).text_size(15).font_medium().w_fill();
            });
            ui.row().h(space(if local { 4. } else { 16. }));
        }
    });
}

fn example_card(ui: &mut Ui<'_>, before: bool, scale: f32) {
    ui.column()
        .w_fill()
        .h(((if before { 89. } else { 100. }) * scale).round())
        .bg(if before { WASH } else { Color::hex(0xeaf6f0) })
        .rounded(10)
        .px(28)
        .children(|ui| {
            ui.row().h((10. * scale).round());
            ui.text(if before {
                "示例输入"
            } else {
                "示例结果"
            })
            .text_size(14)
            .line_height(21)
            .font_medium()
            .text_color(if before { MUTED } else { TEAL });
            ui.row().h((17. * scale).round());
            ui.rich_text::<()>(|t| {
                if before {
                    t.text("https://example.com/guide?id=42").mono();
                    t.text("&utm_source=newsletter")
                        .mono()
                        .line_through()
                        .text_color(Color::hex(0x943a24))
                        .bg(Color::hex(0xfce0d2));
                    t.text("#install").mono();
                } else {
                    t.text("https://example.com/guide?id=42#install").mono();
                }
            })
            .w_fill()
            .text_size(if before { 15.6 } else { 17. })
            .line_height(25);
        });
}
