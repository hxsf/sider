//! A separate private panel keeps recorded physical chords out of search,
//! editable fields and paste commands. Registration always requires a second
//! gesture, after release, against the proposal that was actually displayed.
use super::*;
use cliploom::platform::{Binding, Fault};
use cpui::{Align, KeyCode, Mods};
use std::time::Duration;

pub(super) struct Recorder {
    which: Binding,
    pending: Option<Option<Hotkey>>,
    error: Option<&'static str>,
    rejected: Vec<String>,
    revision: u64,
    shown: Option<u64>,
}

impl Panel {
    pub(super) fn open_recorder(&mut self, ui: &mut Ui<'_>, s: &mut State, which: Binding) {
        if self.recorder.is_some() || !ui.window_focused() {
            return;
        }
        if let Err(error) = s.begin_recording_key(which) {
            s.message = Some(error.message());
            return;
        }
        self.recorder = Some(Recorder {
            which,
            pending: None,
            error: None,
            rejected: Vec::new(),
            revision: 0,
            shown: None,
        });
        self.editing = false;
        self.field = None;
        ui.clear_focus();
        ui.request_repaint();
        s.wake();
    }

    pub(super) fn recorder_tag(&self) -> u64 {
        match self.recorder.as_ref().map(|r| r.which) {
            Some(Binding::Panel) => 235,
            Some(Binding::Direct) => 236,
            None => 0,
        }
    }

    pub(super) fn draw_recorder(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32) {
        let Some(r) = self.recorder.as_mut() else {
            return;
        };
        if s.recording_key() == Some(r.which) && r.draw(ui, s, w) {
            return;
        }
        s.end_recording_key();
        self.recorder = None;
        ui.clear_focus();
        ui.request_repaint();
        s.wake();
    }
}

fn modifiers(m: Mods) -> u8 {
    (u8::from(m.ctrl) * Hotkey::CTRL)
        | (u8::from(m.alt) * Hotkey::ALT)
        | (u8::from(m.shift) * Hotkey::SHIFT)
        | (u8::from(m.cmd) * Hotkey::CMD)
}

fn held_parts(m: Mods) -> Vec<String> {
    let labels = if cfg!(target_os = "macos") {
        ["⌃", "⌥", "⇧", "⌘"]
    } else {
        [
            "Ctrl",
            "Alt",
            "Shift",
            if cfg!(windows) { "Win" } else { "Super" },
        ]
    };
    [m.ctrl, m.alt, m.shift, m.cmd]
        .into_iter()
        .zip(labels)
        .filter(|(held, _)| *held)
        .map(|(_, label)| label.to_owned())
        .collect()
}

fn physical(shortcut: Shortcut) -> Result<Hotkey, &'static str> {
    let key = match shortcut.key {
        KeyCode::Char(c) => c,
        KeyCode::Named(Key::Space) => ' ',
        _ => return Err("请选择字母、数字、标点或空格键"),
    };
    Hotkey::new(modifiers(shortcut.mods), key)
}

impl Recorder {
    fn proposal(&mut self, ui: &mut Ui<'_>, candidate: Option<Option<Hotkey>>) {
        self.pending = candidate;
        self.shown = None;
        self.revision = self.revision.wrapping_add(1);
        self.error = None;
        self.rejected.clear();
        ui.clear_focus();
        ui.request_repaint();
    }

    fn capture(&mut self, ui: &mut Ui<'_>, s: &mut State) -> Option<(Mods, bool)> {
        if ui.take_key(Key::Escape) {
            return None;
        }
        let (held, down, keys) = ui.record_shortcut()?;
        if keys.iter().any(|k| k.key == KeyCode::Named(Key::Escape)) {
            return None;
        }
        let registered = s.take_recorded_key();
        let local = match keys {
            [] if registered.is_none() => return Some((held, down)),
            [] => None,
            [one] => Some(*one),
            _ => {
                self.proposal(ui, None);
                self.error = Some("一次只按一个主键，请松开后重试");
                return Some((held, down));
            }
        };
        self.proposal(ui, None);
        match (local.map(physical), registered) {
            (Some(Ok(k)), Some(other)) if k != other => {
                self.error = Some("检测到两组按键，请松开后重试");
            }
            (Some(Err(reason)), _) => {
                self.error = Some(reason);
                if let Some(shortcut) = local {
                    self.rejected = held_parts(shortcut.mods);
                    let primary = match shortcut.key {
                        KeyCode::Char(c) if c.is_ascii_graphic() => {
                            c.to_ascii_uppercase().to_string()
                        }
                        KeyCode::Named(Key::Space) => "空格".into(),
                        _ => "?".into(),
                    };
                    self.rejected.push(primary);
                }
            }
            (Some(Ok(key)), _) | (_, Some(key)) => self.pending = Some(Some(key)),
            _ => (),
        }
        Some((held, down))
    }

    fn draw(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32) -> bool {
        let Some((held, down)) = self.capture(ui, s) else {
            return false;
        };
        let panel = self.which == Binding::Panel;
        let current = if panel { s.panel_key } else { s.direct_key };
        let resave = panel && s.can_resave_panel_key();
        let can_stop = !panel || s.tray();
        let compact = w < 580.;
        let short = ui.window_size().1 < 365.;
        let holding = held != Mods::default() || down;
        let waiting = self
            .pending
            .flatten()
            .is_some_and(|key| !s.binding_released(key));
        if waiting {
            ui.request_repaint_after(Duration::from_millis(80));
        }
        let ready = !holding
            && !waiting
            && self.error.is_none()
            && self
                .pending
                .is_some_and(|key| (key != current || resave) && (key.is_some() || can_stop));
        let seen = self.shown == Some(self.revision);
        self.shown = ready.then_some(self.revision);

        let mut cancel = false;
        ui.row()
            .w_fill()
            .h(36)
            .gap(9)
            .items_center()
            .children(|ui| {
                glyph(ui, I::Keyboard, 22., TEAL);
                ui.text(if panel {
                    "录制面板快捷键"
                } else {
                    "录制直接增强快捷键"
                })
                .font_bold()
                .text_size(if compact { 16 } else { 19 });
                ui.row().w_fill().h(32).drag_window();
                cancel = ui
                    .button("取消  Esc")
                    .aria_label("取消")
                    .small()
                    .ghost()
                    .clicked();
            });
        if cancel {
            return false;
        }

        let (badge, color) = if self.error.is_some() {
            ("请重新录制", WARN)
        } else if self.pending.is_none() {
            ("正在录制", TEAL)
        } else if waiting || holding {
            ("等待松键", MUTED)
        } else if self.pending == Some(current) && !resave {
            ("当前组合", MUTED)
        } else {
            ("待保存", TEAL)
        };

        ui.column()
            .fill()
            .rounded(14)
            .bg(WHITE)
            .border(1, STROKE)
            .p(if short || compact { 10 } else { 20 })
            .gap(if short { 4 } else { 10 })
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(28)
                    .items_center()
                    .gap(8)
                    .children(|ui| {
                        hint(ui, "当前");
                        ui.text(chord(current))
                            .font_semibold()
                            .text_size(14)
                            .w_fill()
                            .truncate();
                        chip(
                            ui,
                            badge,
                            color,
                            if self.error.is_some() {
                                Color::hex(0xffeee5)
                            } else {
                                PALE
                            },
                        );
                    });
                ui.column()
                    .fill()
                    .center()
                    .gap(if short { 8 } else { 14 })
                    .children(|ui| {
                        let waiting_key =
                            self.pending.is_none() && (self.rejected.is_empty() || holding);
                        let caps = if waiting_key {
                            let mut parts = held_parts(held);
                            if parts.is_empty() {
                                parts.push("修饰键".into());
                            }
                            parts.push("主键".into());
                            parts
                        } else {
                            match self.pending {
                                Some(Some(key)) => key.display_parts(),
                                Some(None) => vec!["未绑定".into()],
                                None => self.rejected.clone(),
                            }
                        };
                        keycaps(
                            ui,
                            &caps,
                            waiting_key,
                            holding,
                            compact,
                            short,
                            self.error.is_some(),
                        );
                        let tip = self.error.unwrap_or_else(|| match self.pending {
                            Some(None) => {
                                if panel {
                                    "保存后请通过托盘或菜单栏打开面板"
                                } else {
                                    "保存后将停用直接增强"
                                }
                            }
                            Some(_) if holding || waiting => "请松开所有按键，再确认保存",
                            Some(value) if value == current && resave => {
                                "保存后，下次启动将使用当前组合"
                            }
                            Some(value) if value == current => "已是当前快捷键，请换一个组合或取消",
                            Some(_) => "确认保存后生效，也可以重新录制",
                            None if holding => "继续按一个字母、数字、标点或空格键",
                            None if cfg!(target_os = "macos") => {
                                "按住 Control、Option 或 Command，再按一个主键"
                            }
                            None => "按住 Ctrl 或 Alt，再按一个主键",
                        });
                        ui.text(tip)
                            .text_size(if compact { 13 } else { 15 })
                            .font_medium()
                            .text_color(if self.error.is_some() { WARN } else { INK })
                            .w_fill()
                            .text_align(Align::Center);
                    });
                if !short {
                    ui.text(if panel {
                        "按一次呼出，再按一次收起。系统粘贴快捷键保持不变。"
                    } else {
                        "仅本次有效。请在目标窗口使用，发键授权需单独开启。"
                    })
                    .w_fill()
                    .text_align(Align::Center)
                    .text_color(MUTED)
                    .text_size(13);
                }
            });
        let mut save = false;
        ui.row()
            .w_fill()
            .h(38)
            .gap(if compact { 4 } else { 8 })
            .items_center()
            .children(|ui| {
                if panel
                    && ui
                        .button("恢复默认")
                        .small()
                        .ghost()
                        .tooltip(format!("使用 {}", Hotkey::DEFAULT_PANEL.label()))
                        .clicked()
                {
                    self.proposal(ui, Some(Some(Hotkey::DEFAULT_PANEL)));
                    return;
                }
                let stop = ui
                    .button(if compact { "停用" } else { "停用快捷键" })
                    .aria_label("停用快捷键")
                    .small()
                    .ghost()
                    .tooltip(if can_stop {
                        "清空快捷键，保存后生效"
                    } else {
                        "当前桌面没有托盘，请保留面板快捷键"
                    })
                    .disabled(current.is_none() && !resave || !can_stop);
                if stop.clicked() {
                    self.proposal(ui, Some(None));
                    return;
                }
                ui.spacer();
                if ui
                    .button("重新录制")
                    .small()
                    .outline()
                    .disabled(self.pending.is_none() && self.error.is_none())
                    .clicked()
                {
                    self.proposal(ui, None);
                    return;
                }
                save = ui.key(("record-save", self.revision, ready), |ui| {
                    ui.button("保存快捷键")
                        .small()
                        .primary()
                        .disabled(!ready)
                        .clicked()
                });
            });

        if ready
            && seen
            && self.shown == Some(self.revision)
            && (save || ui.key_pressed(Key::Enter))
            && let Some(candidate) = self.pending
            && s.recording_key() == Some(self.which)
            && candidate.is_none_or(|key| s.binding_released(key))
        {
            match s.set_binding(self.which, candidate) {
                Ok(()) => {
                    s.message = Some(if panel {
                        "面板快捷键已更新"
                    } else {
                        "本次快捷键已更新"
                    });
                    return false;
                }
                Err(error) => {
                    self.error = Some(if error == Fault::Conflict {
                        "组合已被占用，原设置未变。请换一个组合。"
                    } else {
                        error.message()
                    });
                    self.shown = None;
                    ui.request_repaint();
                }
            }
        }
        true
    }
}

fn keycaps(
    ui: &mut Ui<'_>,
    keys: &[String],
    listening: bool,
    held: bool,
    compact: bool,
    short: bool,
    invalid: bool,
) {
    let small = compact || short;
    let crowded = compact && keys.len() > 3;
    let gap = if crowded {
        3
    } else if compact {
        6
    } else {
        10
    };
    ui.row()
        .w_fill()
        .h(if small { 46 } else { 64 })
        .center()
        .gap(gap)
        .children(|ui| {
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    ui.text("+")
                        .text_color(MUTED)
                        .text_size(if compact { 13 } else { 18 });
                }
                let placeholder = listening && (!held || i + 1 == keys.len());
                let (bg, fg, border) = if placeholder {
                    (WASH, MUTED, STROKE)
                } else if invalid {
                    (Color::hex(0xfff6ee), WARN, Color::hex(0xf2c7a9))
                } else if i + 1 == keys.len() {
                    (TEAL, WHITE, TEAL)
                } else {
                    (PALE, TEAL, Color::hex(0xa2cfc4))
                };
                ui.row()
                    .h(if small { 40 } else { 56 })
                    .min_w(if crowded {
                        33
                    } else if small {
                        44
                    } else {
                        60
                    })
                    .px(if crowded {
                        5
                    } else if compact {
                        10
                    } else {
                        16
                    })
                    .center()
                    .rounded(9)
                    .border(1, border)
                    .bg(bg)
                    .shadow_sm()
                    .children(|ui| {
                        ui.text(key)
                            .font_semibold()
                            .text_color(fg)
                            .text_size(if crowded {
                                13
                            } else if small {
                                16
                            } else {
                                20
                            });
                    });
            }
        });
}
