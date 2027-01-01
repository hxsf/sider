//! Session-local editor for a fresh manual entry or an approved preview.
//! A private CPUI scope keeps the textarea's undo history out of other pages.
use super::*;
use cliploom::{platform::Fault, session::EDIT_LIMIT};
use zeroize::Zeroize;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Entry,
    Edit,
    Empty,
    Scratch,
}

pub(super) struct Compose {
    scope: u64,
    kind: Kind,
    text: String,
    error: Option<&'static str>,
}

impl Drop for Compose {
    fn drop(&mut self) {
        self.text.zeroize();
    }
}

impl Panel {
    pub(super) fn composing(&self, s: &State) -> bool {
        s.visible
            && !s.quit
            && self.compose.as_ref().is_some_and(|draft| {
                draft.scope == s.scope
                    && if draft.kind == Kind::Scratch {
                        s.screen == Screen::Start && s.library_blocked()
                    } else {
                        s.editing_copy()
                    }
            })
    }

    // If the library could not load, its policy is unknown. Keep the text
    // entirely in this private editor. It cannot become a Session draft,
    // clipboard operation or storage request, including after a retry.
    pub(super) fn open_scratch(&mut self, ui: &mut Ui<'_>, s: &State) {
        if self.compose.is_none()
            && s.visible
            && !s.quit
            && s.screen == Screen::Start
            && s.library_blocked()
            && !s.is_saving()
            && !s.busy()
        {
            self.compose = Some(Compose {
                scope: s.scope,
                kind: Kind::Scratch,
                text: String::new(),
                error: None,
            });
            self.editing = false;
            ui.clear_focus();
            ui.request_repaint();
        }
    }

    pub(super) fn begin_compose(&mut self, ui: &mut Ui<'_>, s: &mut State, edit: bool) {
        if self.compose.is_some() {
            return;
        }
        let text = s.begin_edit(edit);
        self.start_compose(ui, s, if edit { Kind::Edit } else { Kind::Entry }, text);
    }

    pub(super) fn begin_empty_compose(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        view: cliploom::model::ViewKey,
    ) {
        if self.compose.is_none() {
            let text = s.begin_empty_edit(view);
            self.start_compose(ui, s, Kind::Empty, text);
        }
    }

    fn start_compose(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        kind: Kind,
        text: Result<String, Fault>,
    ) {
        match text {
            Ok(text) => {
                self.field = None;
                s.cancel_field_paste();
                self.presented_action = None;
                self.editing = false;
                ui.clear_focus();
                self.compose = Some(Compose {
                    scope: s.scope,
                    kind,
                    text,
                    error: None,
                });
            }
            Err(Fault::TooLarge) => s.message = Some("超过 64 KiB，暂不支持编辑副本"),
            Err(error) => s.message = Some(error.message()),
        }
        ui.request_repaint();
    }

    pub(super) fn cancel_compose(&mut self, ui: &mut Ui<'_>) {
        self.compose = None;
        self.editing = false;
        ui.clear_focus();
        ui.request_repaint();
    }

    pub(super) fn draw_compose(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, ime: bool) {
        if !self.composing(s) {
            self.cancel_compose(ui);
            return;
        }
        let Some(draft) = &mut self.compose else {
            return;
        };
        if ime {
            // Keep the committed text. A candidate confirmation is not a
            // textarea newline or a keyboard activation of the footer.
            ui.take_key(Key::Enter);
            ui.take_key(Key::Space);
        }
        ui.row()
            .w_fill()
            .h(34)
            .gap(10)
            .items_center()
            .children(|ui| {
                ui.text(if draft.kind == Kind::Scratch {
                    "临时编辑"
                } else if draft.kind == Kind::Empty {
                    "编辑空白副本"
                } else if draft.kind == Kind::Edit {
                    "编辑副本"
                } else {
                    "手动录入"
                })
                .text_size(18)
                .font_semibold();
                if w >= 540. {
                    chip(
                        ui,
                        if draft.kind == Kind::Scratch {
                            "仅内存"
                        } else {
                            "纯文本"
                        },
                        TEAL,
                        PALE,
                    );
                }
                ui.row().w_fill().h(32).drag_window();
                let count = draft.text.chars().count();
                if w >= 540. {
                    hint(
                        ui,
                        format!("{count} 个字符 · {} / {EDIT_LIMIT} 字节", draft.text.len()),
                    );
                } else {
                    hint(ui, format!("{count} 个字符"));
                }
            });

        let empty_copy = draft.kind == Kind::Empty;
        let input = ui
            .textarea(&mut draft.text)
            .aria_label("副本文本")
            .placeholder(if empty_copy {
                "输入新文字，再预览副本"
            } else {
                "输入文字，回车换行"
            })
            .w_fill()
            .h_fill()
            .autofocus()
            // CPUI limits characters. Leave one overflow character so a
            // clipped batch can never be accepted as a complete draft.
            .max_length(EDIT_LIMIT + 1)
            .response();
        self.editing = input.focused();
        if input.changed() {
            draft.error = None;
            ui.request_repaint();
        }
        if input.focused() && ui.take_isolated_paste() {
            draft.error = Some("请直接输入文字，此处不读取系统剪贴板");
        }

        let too_large = draft.text.len() > EDIT_LIMIT;
        let blank = empty_copy && draft.text.trim().is_empty();
        let error = if too_large && draft.kind != Kind::Scratch {
            Some("超过 64 KiB，请缩短后再预览")
        } else if blank && !draft.text.is_empty() {
            Some("请输入非空白文字，再预览副本")
        } else {
            draft.error
        };
        let note = error.unwrap_or(if draft.kind == Kind::Scratch {
            "只可键入。关闭后清空，不读写剪贴板或历史。"
        } else if empty_copy {
            "保留原内容，预览不会复制或保存"
        } else if draft.kind == Kind::Edit {
            "原记录保持不变，预览不会复制或保存"
        } else {
            "仅在本次面板中编辑，预览不会复制或保存"
        });
        let status = |ui: &mut Ui<'_>| {
            ui.text(note)
                .w_fill()
                .truncate()
                .text_color(if error.is_some() { WARN } else { MUTED })
                .text_size(13);
        };
        let compact = w < 580.;
        if compact {
            status(ui);
        }
        let mut cancel = false;
        let mut preview = false;
        ui.row()
            .w_fill()
            .h(40)
            .gap(10)
            .items_center()
            .children(|ui| {
                if compact {
                    ui.spacer();
                } else {
                    status(ui);
                }
                if draft.kind == Kind::Scratch {
                    cancel = ui.button("关闭并丢弃").outline().disabled(ime).clicked();
                    return;
                }
                cancel = ui.button("取消").outline().disabled(ime).clicked();
                preview = ui
                    .button("预览副本")
                    .primary()
                    .disabled(ime || s.busy() || too_large || blank || draft.text.is_empty())
                    .clicked();
            });

        if cancel {
            if draft.kind != Kind::Scratch {
                s.cancel_edit();
            }
            self.cancel_compose(ui);
        } else if preview {
            match s.accept_edit(&draft.text) {
                Ok(()) => {
                    self.actions_scope = None;
                    self.cancel_compose(ui);
                }
                Err(error) => {
                    draft.error = Some(error.message());
                    ui.request_repaint();
                }
            }
        }
    }
}
