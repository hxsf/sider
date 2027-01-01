pub(super) mod hotkeys;
use super::library::{Clear, Page};
use super::*;
use cliploom::{model::Policy, platform::Binding};
use cpui::Sizing;

// Below this width the shortcut control leaves too little room for its
// caption. Keep the same control order while moving values below labels.
const STACK_BELOW: f32 = 540.;

#[derive(Default)]
pub(super) struct Draft {
    pub(super) tab: u8,
    strict: bool,
    excluded: String,
    mask: String,
    mask_enabled: bool,
    revision: u64,
}
impl From<&Policy> for Draft {
    fn from(p: &Policy) -> Self {
        Self {
            strict: p.strict,
            excluded: p.excluded.join(", "),
            mask_enabled: p.mask.is_some(),
            ..Default::default()
        }
    }
}

impl Draft {
    pub(super) fn for_session(s: &State) -> Self {
        let mut draft = Self::from(&s.policy);
        if s.mask_reset_required() {
            draft.tab = 1;
            draft.mask_enabled = true;
        }
        draft
    }
    fn policy(&self, previous: &Policy) -> Option<Policy> {
        let mask = if self.mask_enabled {
            if self.mask.is_empty() {
                Some(previous.mask.clone()?)
            } else {
                Some(self.mask.clone())
            }
        } else {
            None
        };
        let excluded = self
            .excluded
            .split([',', '，'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        Some(Policy {
            images: previous.images,
            strict: self.strict,
            excluded,
            mask,
        })
    }
}

impl Panel {
    pub(super) fn binding_control(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        which: Binding,
        enabled: bool,
        welcome: bool,
    ) {
        let (key, label) = match which {
            Binding::Panel => (s.panel_key, "录制面板快捷键"),
            Binding::Direct => (s.direct_key, "录制直接增强快捷键"),
        };
        let w = ui.window_size().0;
        let condensed = w < 640. || welcome && ui.window_size().1 < 420.;
        let title = if condensed {
            format!("{}    录制", chord(key))
        } else {
            "录制快捷键".to_owned()
        };
        let small = condensed || ui.window_size().1 < 360.;

        let mut control = |ui: &mut Ui<'_>| {
            let b = ui
                .button(&title)
                .aria_label(label)
                .tooltip(format!("{} · 当前{}", label, chord(key)))
                .icon(I::Keyboard)
                .outline()
                .disabled(!enabled || s.busy() || s.is_saving());
            let b = if small { b.small() } else { b };
            if (if welcome && !condensed { b.w_fill() } else { b }).clicked() {
                self.open_recorder(ui, s, which);
            }
        };
        if welcome || condensed {
            control(ui);
        } else {
            ui.row().items_center().gap(14).children(|ui| {
                binding_caps(ui, key, false);
                control(ui);
            });
        }
    }
}

pub(super) fn binding_caps(ui: &mut Ui<'_>, key: Option<Hotkey>, large: bool) {
    let Some(key) = key else {
        ui.text("未绑定")
            .text_size(if large { 20 } else { 14 })
            .text_color(MUTED);
        return;
    };
    let parts = key.display_parts();
    let wide = large && parts.len() <= 3;
    ui.row()
        .items_center()
        .gap(if wide { 8 } else { 4 })
        .children(|ui| {
            for part in parts {
                ui.row()
                    .h(if wide {
                        56
                    } else if large {
                        40
                    } else {
                        30
                    })
                    .min_w(if wide {
                        56
                    } else if large {
                        36
                    } else {
                        30
                    })
                    .px(if wide { 10 } else { 6 })
                    .bg(WHITE)
                    .border(1, Color::hex(0xc9dcd5))
                    .rounded(if wide { 12 } else { 7 })
                    .shadow(
                        if wide { 5 } else { 2 },
                        if large { 3 } else { 1 },
                        PINE.alpha(0.12),
                    )
                    .center()
                    .children(|ui| {
                        ui.text(part)
                            .text_size(if wide {
                                24
                            } else if large {
                                17
                            } else {
                                14
                            })
                            .font_semibold()
                            .text_color(PINE);
                    });
            }
        });
}

fn pref_row(ui: &mut Ui<'_>, label: &str, text: &str, control: impl FnOnce(&mut Ui<'_>)) {
    let row = if ui.window_size().0 < STACK_BELOW {
        ui.column().gap(6)
    } else {
        ui.row().min_h(52).gap(12).items_center()
    };
    row.w_fill().children(|ui| {
        ui.column().w_fill().gap(4).children(|ui| {
            ui.text(label).text_size(15).font_semibold();
            ui.text(text).w_fill().text_size(13).text_color(MUTED);
        });
        control(ui)
    });
}

fn status_row(ui: &mut Ui<'_>, label: &str, value: String) {
    let row = if ui.window_size().0 < STACK_BELOW {
        ui.column().gap(3)
    } else {
        ui.row().min_h(26).gap(12).items_center()
    };
    row.w_fill().children(|ui| {
        ui.text(label).w(112).font_semibold();
        ui.text(value).w_fill().text_color(MUTED);
    });
}

impl Panel {
    pub(super) fn settings(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, ime: bool) {
        if hotkeys::full(w, ui.window_size().1, self.prefs.tab) {
            self.shortcut_settings(ui, s, w);
            return;
        }
        self.title(ui, s, "偏好设置");
        if s.screen != Screen::Settings || !s.visible {
            return;
        }
        if s.checking_mask() {
            ui.spacer();
            ui.text("正在核对历史与收藏…").font_semibold();
            ui.spacer();
            return;
        }
        let narrow = w < 710.;
        let short = ui.window_size().1 < 352.;
        let tab_height = ui.window_size().1;
        let compact_tabs = tab_height < 415.;
        let gap = if narrow { 8 } else { 14 };
        ui.row().fill().gap(gap).children(|ui| {
            let mut menu = ui.theme();
            let grid = tab_height < 380.;
            menu.control_height_sm = menu.control_height_sm.max(32.);
            let sections = [
                (I::Keyboard, "快捷键与粘贴", "快捷键"),
                (I::ShieldCheck, "隐私与历史", "隐私"),
                (I::Monitor, "系统能力", "能力"),
                (I::Cpu, "运行状态", "状态"),
                (I::Database, "本机历史", "历史"),
                (I::FileText, "管理模板", "模板"),
                (I::ListTree, "规则与流程", "规则"),
            ];
            let columns = if grid { 2 } else { 1 };
            let rail = match (grid, narrow) {
                (true, true) => 74.,
                (true, false) => 186.,
                (false, true) => 46.,
                (false, false) => 172.,
            };
            let mut choice = None;
            ui.with_theme(menu, |ui| {
                ui.column()
                    .w(rail)
                    .h_fill()
                    .gap(if compact_tabs { 4 } else { 6 })
                    .children(|ui| {
                        for (row, pair) in sections.chunks(columns).enumerate() {
                            ui.row().w_fill().items_center().gap(4).children(|ui| {
                                for (col, &(icon, label, compact)) in pair.iter().enumerate() {
                                    let tab = (row * columns + col) as u8;
                                    let name = if grid && !narrow { compact } else { label };
                                    let button = ui.button(name).icon(icon).aria_label(label);
                                    let button = if compact_tabs { button.small() } else { button };
                                    let button = if narrow {
                                        button.icon_only().tooltip(label)
                                    } else if grid {
                                        button.tooltip(label)
                                    } else {
                                        button
                                    };
                                    let button = if grid {
                                        button.w((rail - 4.) / 2.)
                                    } else {
                                        button.w_fill()
                                    };
                                    if (if self.prefs.tab == tab {
                                        button.primary()
                                    } else {
                                        button.ghost()
                                    })
                                    .clicked()
                                    {
                                        choice = Some(tab);
                                    }
                                }
                            });
                        }
                    });
            });
            match choice {
                Some(6) => {
                    self.open_rules(ui, s, None);
                    return;
                }
                Some(5) => {
                    self.open_templates(ui, s);
                    return;
                }
                Some(tab) => {
                    self.prefs.tab = tab;
                    s.message = None;
                    ui.clear_focus();
                    self.editing = false;
                }
                None => (),
            }
            ui.scroll()
                .fill()
                .px(if narrow { 12 } else { 18 })
                .py(if short { 10 } else { 14 })
                .gap(if short { 8 } else { 10 })
                .rounded(14)
                .border(1, STROKE)
                .bg(WHITE)
                .children(|ui| {
                    ui.key(self.prefs.tab, |ui| match self.prefs.tab {
                        0 => self.bindings(ui, s),
                        1 => self.privacy(ui, s, w),
                        2 => Self::capabilities(ui, s),
                        3 => Self::diagnostics(ui, s),
                        _ => self.library_settings(ui, s),
                    });
                });
        });
        ui.row()
            .w_fill()
            .h(40)
            .gap(12)
            .items_center()
            .children(|ui| {
                let policy = (self.prefs.tab == 1)
                    .then(|| self.prefs.policy(&s.policy))
                    .flatten();
                let keep = self.prefs.tab == 1
                    && s.preserves_masked_history(policy.as_ref().unwrap_or(&s.policy));
                let msg = (self.prefs.tab == 0)
                    .then(|| s.panel_shortcut_note())
                    .flatten()
                    .or_else(|| s.library_note())
                    .or(s.message)
                    .unwrap_or(match self.prefs.tab {
                        0 if s.is_saved() => "保留面板快捷键。发送按键需每次单独开启。",
                        0 => "记住面板快捷键，直接增强仅本次有效。",
                        1 if keep && s.recording == Recording::Stopped => {
                            "核对通过后保留历史，仍为全部停止。"
                        }
                        1 if keep => "核对通过后保留已遮盖的记录和收藏。记录仍会暂停。",
                        1 if s.is_saved() => "更改保护设置会清空本机历史，包括收藏。",
                        1 => "应用保护设置会清空现有历史，从下一次复制生效。",
                        2 => "本页每 2 秒刷新。实际操作前还会再次检查。",
                        4 if s.recording == Recording::Stopped => {
                            "已全部停止。点完成查看恢复选项。"
                        }
                        4 if s.is_saving() => "正在保存到本机…",
                        4 if s.is_saved() => "本机历史只保留在这台设备上。",
                        4 => "本次记录不会自动移入本机历史。",
                        _ => "计数仅保存在内存中，不包含剪贴板正文。",
                    });
                ui.text(msg)
                    .w_fill()
                    .line_height(17)
                    .line_clamp(2)
                    .text_size(13)
                    .text_color(if s.library_blocked() {
                        WARN
                    } else if s.message.is_some() {
                        TEAL
                    } else {
                        MUTED
                    });
                if self.prefs.tab == 4
                    && !s.library_blocked()
                    && matches!(s.recording, Recording::On | Recording::Paused)
                    && ui
                        .button(if narrow {
                            "全部停止"
                        } else {
                            "全部停止并保留历史"
                        })
                        .aria_label("全部停止并保留历史")
                        .tooltip("立即停止采集、回写、单次读取和增强，保留现有历史")
                        .outline()
                        .small()
                        .disabled(ime)
                        .clicked()
                {
                    s.set_recording(Recording::Stopped);
                    return;
                }
                if self.prefs.tab == 1 {
                    let can = policy
                        .as_ref()
                        .is_some_and(|p| p != &s.policy || s.mask_reset_required());
                    let label = if keep && self.prefs.mask_enabled {
                        "核对并保留历史"
                    } else if keep {
                        "停用遮盖并保留历史"
                    } else if s.is_saved() && s.count() > 0 {
                        "应用并清空（含收藏）"
                    } else if s.mask_reset_required() && !self.prefs.mask_enabled {
                        "确认停用遮盖"
                    } else if s.count() > 0 {
                        "应用并清空历史"
                    } else {
                        "应用保护"
                    };
                    // A press on a non-destructive choice must not follow
                    // a later change of scope onto the erase action.
                    if ui.key(("apply-policy", label, self.prefs.revision), |ui| {
                        ui.button(label)
                            .primary()
                            .disabled(
                                !can || s.library_blocked() || s.is_saving() || s.busy() || ime,
                            )
                            .clicked()
                    }) && let Some(p) = policy
                    {
                        s.set_policy(p);
                    }
                } else if ui.button("完成").primary().w(94).clicked() {
                    s.open(Invocation::default())
                }
            });
    }

    fn library_settings(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        let busy = s.is_saving() || s.busy();
        let saved = s.is_saved();
        let status = if s.library_blocked() {
            "本机历史暂不可用"
        } else if saved {
            "已在本机保留历史"
        } else if s.recording == Recording::Off {
            "记录未开启"
        } else {
            "仅保留本次记录"
        };
        ui.text(status).font_bold().text_size(18);
        if s.library_blocked() {
            ui.text(s.library_note().unwrap_or("已暂停记录，请检查后重试。"))
                .w_fill()
                .text_color(WARN);
            if ui
                .button("重试本机历史")
                .primary()
                .small()
                .disabled(busy || !s.library_available())
                .clicked()
            {
                s.retry_library();
            }
            return;
        }
        if cfg!(any(windows, target_os = "macos"))
            && matches!(s.recording, Recording::On | Recording::Paused)
        {
            let mut pictures = s.images_enabled();
            let blocked = s.mask_reset_required() || s.policy.mask.is_some();
            ui.row().w_fill().items_center().gap(10).children(|ui| {
                if ui
                    .checkbox(&mut pictures, "记录静态图片")
                    .aria_label("记录静态图片")
                    .disabled(busy || blocked && !s.images_enabled())
                    .changed()
                {
                    s.set_images(pictures);
                }
                ui.text(if blocked {
                    "启用遮盖词时不记录图片"
                } else if saved {
                    "单张最多 12 MiB，存图后请使用支持图片的版本"
                } else {
                    "仅本次，单张最多 8 MiB"
                })
                .text_size(12)
                .text_color(MUTED)
                .w_fill()
                .line_clamp(2);
            });
        }
        let size = s.history_bytes();
        let amount = if size >= 1024 * 1024 {
            format!("{:.1} MiB", size as f64 / 1048576.)
        } else if size > 0 {
            format!("{} KiB", size.div_ceil(1024))
        } else {
            "0 KiB".into()
        };
        let capacity = if saved { 64 } else { 8 };
        ui.text(format!(
            "{} 条记录  ·  {} 条收藏  ·  {amount} / {capacity} MiB",
            s.count(),
            s.saved_count()
        ))
        .text_color(TEAL)
        .text_size(14)
        .w_fill();
        line(ui);
        ui.row().w_fill().gap(8).children(|ui| {
            if !saved && s.library_available() && s.recording != Recording::Stopped {
                if ui
                    .button("在本机保留历史")
                    .small()
                    .primary()
                    .disabled(!s.has_platform() || busy || s.mask_reset_required())
                    .clicked()
                {
                    self.open_library(ui, s, Page::Enable);
                }
            } else if saved
                && ui
                    .button("管理分组")
                    .small()
                    .outline()
                    .icon(I::Folders)
                    .disabled(s.groups().is_empty() || busy)
                    .clicked()
            {
                self.open_library(ui, s, Page::Groups);
            }
            if s.recording != Recording::Off
                && ui
                    .button("清理记录…")
                    .icon(I::Trash)
                    .small()
                    .outline()
                    .disabled(busy)
                    .clicked()
            {
                s.screen = Screen::Clear;
            }
        });
        ui.text(if saved {
            "普通记录最多保留 30 天或 1,000 条，先到为准。收藏免于普通清理，仍占用容量。"
        } else if s.library_available() {
            "仅本次记录退出时会清空。开启本机历史后，新记录可跨重启使用，也可收藏和分组。"
        } else {
            "当前桌面只支持临时记录，退出时清空。"
        })
        .text_size(13)
        .text_color(MUTED)
        .line_height(19)
        .w_fill();
        if matches!(s.recording, Recording::On | Recording::Paused) {
            ui.text("暂停记录仍可手动使用历史。全部停止还会取消待处理的任务、关闭单次读取与增强，保留历史和设置。")
                .text_size(13).text_color(MUTED).line_height(19).w_fill();
        }
    }

    fn bindings(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        let capable = s.has_platform() && !cfg!(target_os = "linux");
        let active = s.can_configure_direct();
        pref_row(
            ui,
            "呼出或收起面板",
            "录制后在本机保留，冲突时保留原设置。",
            |ui| self.binding_control(ui, s, Binding::Panel, s.has_platform(), false),
        );
        line(ui);
        let mut send = s.send_enabled;
        let why = if !capable {
            "此桌面仅支持复制。"
        } else if !active {
            "先开启本次记录，再单独授权发送按键。"
        } else if send && !s.can_send() {
            "系统权限或目标检测暂不可用，仅支持复制。"
        } else {
            "从目标窗口呼出面板，确认后发出一次粘贴请求。"
        };
        pref_row(ui, "向原窗口粘贴", why, |ui| {
            let disabled = !capable || !active && !send;
            if ui
                .checkbox(&mut send, "允许发送按键")
                .disabled(disabled)
                .changed()
            {
                s.set_send(send)
            }
        });
        line(ui);
        pref_row(
            ui,
            "直接增强",
            if s.recording == Recording::Paused {
                "暂停时每次先询问，恢复记录后快捷键解绑。"
            } else {
                "去除首尾空白后粘贴纯文本。原样格式无法核实时停止。"
            },
            |ui| {
                if cfg!(target_os = "macos") && capable && active && s.send_enabled && !s.can_send()
                {
                    if ui
                        .button("打开系统设置")
                        .small()
                        .outline()
                        .disabled(s.busy())
                        .clicked()
                    {
                        s.open_send_settings();
                    }
                } else {
                    self.binding_control(
                        ui,
                        s,
                        Binding::Direct,
                        capable && active && s.send_enabled && s.can_send(),
                        false,
                    )
                }
            },
        );
    }
    fn privacy(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32) {
        let p = &mut self.prefs;
        if s.mask_reset_required() {
            ui.text("锁屏或退出后需重新输入遮盖词。也可取消勾选并确认停用。")
                .w_fill()
                .text_color(WARN)
                .text_size(14);
        }
        let stacked = w < STACK_BELOW;
        let width = if stacked {
            Sizing::FILL
        } else {
            Sizing::Fixed((w * 0.28).clamp(145., 300.))
        };
        self.editing = false;
        let mut changed = false;
        ui.row().w_fill().items_center().gap(10).children(|ui| {
            changed |= ui
                .checkbox(
                    &mut p.strict,
                    if w > 800. {
                        "只采集来源已核实的内容"
                    } else {
                        "严格模式 · 此平台将跳过所有记录"
                    },
                )
                .changed();
            if w > 800. {
                hint(ui, "当前平台无法核实来源，严格模式会跳过所有记录。")
            }
        });
        pref_row(
            ui,
            "排除应用",
            "按显示名或原标识包含匹配，用逗号分隔。未知来源无法排除。",
            |ui| {
                let field = ui
                    .text_input(&mut p.excluded)
                    .aria_label("排除应用")
                    .max_length(256)
                    .w(width)
                    .placeholder("例如 KeePass, 1Password")
                    .response();
                changed |= field.changed();
                self.editing |= field.focused()
            },
        );
        let mask = if stacked {
            ui.column().gap(6)
        } else {
            ui.row().gap(8).items_center()
        };
        mask.w_fill().children(|ui| {
            changed |= ui.checkbox(&mut p.mask_enabled, "遮盖指定文字").changed();
            if !stacked {
                ui.spacer();
            }
            let field = ui
                .text_input(&mut p.mask)
                .password()
                .w(width)
                .aria_label("要遮盖的文字")
                .max_length(128)
                .disabled(!p.mask_enabled)
                .placeholder(if s.policy.mask.is_some() {
                    "留空沿用原规则"
                } else {
                    "按原样匹配并替换为 •••"
                })
                .response();
            changed |= field.changed();
            self.editing |= field.focused()
        });
        if changed {
            p.revision = p.revision.wrapping_add(1);
            s.message = None;
        }
        line(ui);
        ui.row().w_fill().gap(10).items_center().children(|ui| {
            if s.is_saved() {
                hint(ui, format!("{} 条 · 收藏 {}", s.count(), s.saved_count()));
            } else {
                hint(ui, format!("内存历史  {} / 24", s.count()));
            }
            ui.spacer();
            if ui
                .button("清理记录…")
                .icon(I::Trash)
                .small()
                .outline()
                .disabled(s.recording == Recording::Off || s.library_blocked() || s.is_saving())
                .clicked()
            {
                s.screen = Screen::Clear
            }
        });
    }
    fn capabilities(ui: &mut Ui<'_>, s: &State) {
        use cliploom::session::Availability;
        use std::time::{Duration, UNIX_EPOCH};

        // One snapshot for all eight lines. None of these display values
        // authorize reading, restoring focus or dispatching a paste request.
        ui.request_repaint_after(Duration::from_secs(2));
        let report = s.capabilities();
        let secs = report
            .checked_at
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            % 86400;
        let stack = ui.window_size().0 < 650.;
        ui.row().w_fill().gap(10).items_center().children(|ui| {
            if !stack {
                ui.text("系统能力").font_bold().text_size(17);
                ui.spacer();
            }
            ui.text(format!(
                "核对时间  {:02}:{:02}:{:02} UTC",
                secs / 3600,
                secs / 60 % 60,
                secs % 60
            ))
            .text_color(MUTED)
            .text_size(13);
        });
        line(ui);
        for item in report.rows {
            let (color, bg) = match item.state {
                Availability::Available => (TEAL, PALE),
                Availability::Limited | Availability::NeedsConsent => (WARN, Color::hex(0xffefe6)),
                _ => (MUTED, WASH),
            };
            let description = match item.bindings {
                Some((panel, direct)) => format!("面板  {}　增强  {}", chord(panel), chord(direct)),
                None => item.explanation.to_owned(),
            };
            let caption = |ui: &mut Ui<'_>| {
                ui.text(item.label)
                    .w(if stack { 86 } else { 96 })
                    .font_semibold()
                    .text_size(14);
                chip(ui, item.state.label(), color, bg);
            };
            if stack {
                ui.column().w_fill().gap(3).children(|ui| {
                    ui.row().w_fill().items_center().gap(8).children(caption);
                    ui.text(&description)
                        .w_fill()
                        .text_color(MUTED)
                        .text_size(13);
                });
            } else {
                ui.row()
                    .w_fill()
                    .gap(12)
                    .min_h(32)
                    .items_center()
                    .children(|ui| {
                        ui.row().w(186).gap(8).items_center().children(caption);
                        ui.text(description)
                            .w_fill()
                            .text_color(MUTED)
                            .text_size(14);
                    });
            }
        }
    }
    fn diagnostics(ui: &mut Ui<'_>, s: &State) {
        let a = cpui::isolation_stats();
        let verified = s.verified_writes();
        let (r, w, m) = s.stats();
        let os = if cfg!(target_os = "macos") {
            "macOS"
        } else if cfg!(target_os = "windows") {
            "Windows"
        } else {
            "Linux · X11 实验适配"
        };
        let status = if !s.has_platform() {
            "不可用"
        } else if s.tray() {
            "已连接 · 托盘可用"
        } else {
            "已连接 · 无托盘"
        };
        for (key, value) in [
            ("桌面环境", format!("{os}    /    {status}")),
            (
                "剪贴板适配层",
                format!("正文读取请求 {r} 次    写入请求 {w} 次    队列丢弃 {m} 次"),
            ),
            (
                "写后核验",
                format!("代次与归属匹配 {verified} 次    未读回正文"),
            ),
            (
                "界面隔离",
                format!(
                    "已拦截读取 {} 次    写入 {} 次",
                    a.blocked_reads, a.blocked_writes
                ),
            ),
            (
                "界面实际访问",
                format!(
                    "读取 {} 次    写入 {} 次    复位 {} 次",
                    a.system_reads, a.system_writes, a.resets
                ),
            ),
            (
                "新增事件",
                format!("确认保存 {} 次    包含记录和手动另存", s.save_count()),
            ),
            (
                "粘贴请求",
                format!(
                    "尝试发送 {} 次    完整发出 {} 次    发送未知 {} 次",
                    s.send_attempt_count, s.sent_count, s.send_unknown_count
                ),
            ),
        ] {
            status_row(ui, key, value);
        }
    }
    pub(super) fn clear_history(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        self.title(ui, s, "清理记录");
        if s.screen != Screen::Clear {
            return;
        }
        if s.is_saved() {
            self.clear_library(ui, s);
            return;
        }
        ui.column()
            .fill()
            .center()
            .bg(WHITE)
            .rounded(14)
            .gap(12)
            .border(1, STROKE)
            .children(|ui| {
                glyph(ui, I::Trash, 25., DANGER);
                ui.text(format!("清空本次的 {} 条记录？", s.count()))
                    .text_size(20)
                    .font_semibold();
                hint(ui, "本操作无法撤销。系统剪贴板保持不变。");
            });
        ui.row()
            .w_fill()
            .items_center()
            .gap(10)
            .h(40)
            .children(|ui| {
                if ui.button("取消").outline().clicked() {
                    s.show_settings()
                }
                ui.spacer();
                if ui
                    .button("只清空历史")
                    .outline()
                    .disabled(s.count() == 0)
                    .clicked()
                {
                    s.clear()
                }
                if ui.button("停止记录并清空").danger().clicked() {
                    s.set_recording(Recording::Off)
                }
            });
    }

    fn clear_library(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        let busy = s.library_blocked() || s.is_saving() || s.busy();
        ui.column()
            .fill()
            .p(14)
            .gap(10)
            .bg(WHITE)
            .rounded(14)
            .border(1, STROKE)
            .children(|ui| {
                ui.text(format!(
                    "本机历史 {} 条，其中收藏 {} 条",
                    s.count(),
                    s.saved_count()
                ))
                .font_semibold()
                .text_size(16)
                .w_fill();
                let options = [
                    (Clear::Ordinary, "仅删除未收藏的记录"),
                    (Clear::All, "清空全部记录（含收藏）"),
                    (Clear::Stop, "停止记录并清空全部（含收藏）"),
                ];
                ui.select(&mut self.clearing, &options)
                    .w(Sizing::FILL)
                    .aria_label("清理范围")
                    .disabled(busy);
                ui.text(match self.clearing {
                    Clear::Ordinary => {
                        "未收藏的记录即使已分组也会删除。\n保留收藏及其分组，记录开关不变。"
                    }
                    Clear::All => "所有历史和收藏将被删除。记录开关不变。",
                    Clear::Stop => "删除全部历史和收藏，停用本机记录并返回首页。",
                })
                .w_fill()
                .text_color(WARN);
                ui.text("无法撤销。系统剪贴板保持不变。")
                    .text_size(13)
                    .text_color(MUTED)
                    .w_fill();
            });
        ui.row()
            .w_fill()
            .h(38)
            .items_center()
            .gap(10)
            .children(|ui| {
                if ui.button("取消").outline().clicked() {
                    s.show_settings();
                    return;
                }
                ui.spacer();
                let (label, empty) = match self.clearing {
                    Clear::Ordinary => ("确认清理未收藏记录", s.count() <= s.saved_count()),
                    Clear::All => ("确认清空（含收藏）", s.count() == 0),
                    Clear::Stop => ("确认停止并清空（含收藏）", false),
                };
                ui.key((self.clearing, s.count(), s.saved_count()), |ui| {
                    if ui
                        .button(label)
                        .danger()
                        .small()
                        .disabled(busy || empty)
                        .clicked()
                    {
                        match self.clearing {
                            Clear::Ordinary => s.clear_unstarred(),
                            Clear::All => s.clear(),
                            Clear::Stop => s.set_recording(Recording::Off),
                        }
                    }
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn policy_edits_preserve_unshown_literal_until_explicitly_disabled() {
        let p = Policy {
            images: false,
            strict: true,
            excluded: vec!["App".into()],
            mask: Some("private".into()),
        };
        let mut d = Draft::from(&p);
        assert!(d.mask.is_empty());
        assert!(d.policy(&p) == Some(p.clone()));
        d.mask_enabled = false;
        d.excluded = " New， Other, ".into();
        let new = d.policy(&p).unwrap();
        assert!(new.mask.is_none());
        assert_eq!(new.excluded, ["New", "Other"]);
        assert!(
            Draft {
                mask_enabled: true,
                ..Draft::default()
            }
            .policy(&Policy::default())
            .is_none()
        );
    }
}
