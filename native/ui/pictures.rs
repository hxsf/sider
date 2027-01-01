//! Draw only the approved representation. Decoding and clipboard I/O stay
//! outside the panel. CPUI keys its scaled copies by Bitmap identity.
use super::*;
use cliploom::{
    model::{Entry, PictureMeta},
    picture::Raster,
};
use cpui::Bitmap;
use std::sync::Arc;

struct Rendered {
    raster: Arc<Raster>,
    bitmap: Bitmap,
    shown: bool,
}

#[derive(Default)]
pub(super) struct Visible(Vec<Rendered>);

impl Visible {
    pub(super) fn begin(&mut self) {
        for item in &mut self.0 {
            item.shown = false;
        }
    }

    pub(super) fn finish(&mut self, same_page: bool) {
        self.0.retain(|item| same_page && item.shown);
    }

    pub(super) fn bitmap(&mut self, s: &mut State, id: u64, detail: bool) -> Option<Bitmap> {
        // Ask the session on each draw. A revoked or deleted image must
        // not be recoverable from an event number or a former grid slot.
        self.reuse(s.picture(id, detail)?)
    }

    fn reuse(&mut self, raster: Arc<Raster>) -> Option<Bitmap> {
        if let Some(item) = self.0.iter_mut().find(|v| Arc::ptr_eq(&v.raster, &raster)) {
            item.shown = true;
            return Some(item.bitmap.clone());
        }
        if raster.width == 0 || raster.height == 0 {
            return None;
        }
        let bitmap = Bitmap::from_rgba(raster.width, raster.height, raster.rgba.clone())?;
        self.0.push(Rendered {
            raster,
            bitmap: bitmap.clone(),
            shown: true,
        });
        Some(bitmap)
    }
}

pub(super) fn description(pic: PictureMeta) -> String {
    format!("{} · {} × {} 像素", pic.kind.label(), pic.width, pic.height)
}

/// Metadata alone can reject oversized markup. Only an explicit preview
/// has the session's static-format verdict.
pub(super) fn html_limit_note(row: &Entry) -> Option<String> {
    use cliploom::transform::KEEP_HTML_LIMIT;
    (row.html_bytes()? > KEEP_HTML_LIMIT)
        .then(|| format!("HTML 超过 {} KiB 保留上限", KEEP_HTML_LIMIT / 1024))
}

pub(super) fn image(
    ui: &mut Ui<'_>,
    pic: PictureMeta,
    bitmap: Option<&Bitmap>,
    width: f32,
    height: f32,
) {
    if let Some(bitmap) = bitmap {
        let (w, h) = (pic.width.max(1) as f32, pic.height.max(1) as f32);
        let scale = (width.max(1.) / w).min(height.max(1.) / h).min(1.);
        ui.image(bitmap)
            .size((w * scale).round().max(1.), (h * scale).round().max(1.))
            .alt(format!("静态图片 · {}", description(pic)));
    } else {
        hint(ui, "尚无预览");
    }
}

pub(super) fn thumbnail(ui: &mut Ui<'_>, pic: PictureMeta, bitmap: Option<&Bitmap>, width: f32) {
    let (w, h) = ui.window_size();
    let (margin, gap) = spacing(w, h);
    let stacked = if w <= 745. { 32. + gap } else { 0. };
    // Reserve the source row, footer, and the extra navigation row on small screens.
    let height = h - margin - 80. - 2. * gap - stacked - 98.;
    ui.column()
        .fill()
        .bg(WASH)
        .rounded(8)
        .center()
        .overflow_hidden()
        .children(|ui| image(ui, pic, bitmap, width - 30., height));
}

fn spacing(w: f32, h: f32) -> (f32, f32) {
    if h < 352. {
        (20., 8.)
    } else if w >= 850. {
        (36., 12.)
    } else {
        (24., 12.)
    }
}

pub(super) fn copy_note(s: &State) -> &'static str {
    if s.may_fill_empty() {
        "仅在剪贴板仍为空时复制图片"
    } else if !s.anchor_ready() {
        "剪贴板未核对，请刷新重选"
    } else if !s.can_copy_image() {
        "此图片暂时不能复制"
    } else {
        "仅复制图片，请自行粘贴"
    }
}

impl Panel {
    pub(super) fn picture_preview(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, ime: bool) {
        let Some(row) = s.selected_row().cloned() else {
            s.cards();
            return;
        };
        let Some(pic) = row.picture_meta().filter(|_| row.inline().is_some()) else {
            s.cards();
            return;
        };
        self.title(ui, s, "图片预览");
        if !s.visible || s.screen != Screen::Preview {
            return;
        }
        let bitmap = self.pictures.bitmap(s, row.id, true);
        ui.row()
            .w_fill()
            .h(26)
            .items_center()
            .gap(8)
            .children(|ui| {
                chip(ui, pic.kind.label(), TEAL, PALE);
                ui.text(format!("{} × {} 像素", pic.width, pic.height))
                    .font_medium();
                if w >= 590. {
                    hint(ui, format!("{} 字节", pic.encoded_bytes));
                }
                if let Some(app) = self.app_icons.source(ui, &row.origin) {
                    ui.image(&app.bitmap).size(21, 21);
                }
                ui.text(format!("{} · {}", cards::source(&row), cards::age(&row)))
                    .w_fill()
                    .truncate()
                    .text_color(MUTED)
                    .text_size(13);
            });
        let h = ui.window_size().1;
        let (margin, gap) = spacing(w, h);
        let stacked = if w < 640. { 21. + gap } else { 0. };
        let max_height = h - margin - 104. - 3. * gap - stacked - 24.;
        ui.column()
            .fill()
            .center()
            .bg(WHITE)
            .rounded(12)
            .border(1, STROKE)
            .overflow_hidden()
            .children(|ui| image(ui, pic, bitmap.as_ref(), w - margin - 24., max_height));
        self.preview_footer(ui, s, w, ime, s.message.unwrap_or_else(|| copy_note(s)));
    }

    /// A format-specific action is a new confirmation surface. Neither
    /// a bare Enter nor a stale click on the plain-text button can grant it.
    pub(super) fn copy_representation(ui: &mut Ui<'_>, s: &mut State, enabled: bool) {
        ui.take_key(Key::Enter);
        let is_image = s.picture_selected();
        let empty = s.may_fill_empty();
        let allowed = enabled
            && (s.anchor_ready() || empty)
            && if is_image {
                s.can_copy_image()
            } else {
                s.rich_output() && s.can_keep_format()
            };
        let view = s.selected.ready();
        let stamp = view.map(|v| (v.session, v.entry, v.revision));
        let (label, icon, note) = match (is_image, empty) {
            (true, true) => (
                "替换剪贴板并复制图片",
                I::Image,
                "仅在剪贴板仍为空时复制图片，不发送粘贴按键",
            ),
            (false, true) => (
                "替换剪贴板并复制富文本",
                I::Copy,
                "仅在剪贴板仍为空时复制 HTML 和纯文本，不发送粘贴按键",
            ),
            (true, false) => ("复制图片", I::Image, "只复制静态图片，不发送粘贴按键"),
            (false, false) => (
                "复制富文本",
                I::Copy,
                "复制获准的 HTML 和纯文本，不发送粘贴按键",
            ),
        };
        ui.key(
            ("copy-representation", is_image, stamp, allowed, empty),
            |ui| {
                let button = ui
                    .button(label)
                    .primary()
                    .aria_label(label)
                    .tooltip(note)
                    .disabled(!allowed);
                if (if empty { button } else { button.icon(icon) }).clicked()
                    && let Some(view) = view
                {
                    let result = if empty {
                        s.copy_to_empty(view)
                    } else {
                        s.submit(Intent::Copy, view)
                    };
                    if let Err(error) = result {
                        s.message = Some(error.message());
                    }
                }
            },
        );
    }

    pub(super) fn format_switch(
        ui: &mut Ui<'_>,
        s: &mut State,
        row: &Entry,
        w: f32,
        ime: bool,
    ) -> bool {
        let rich = s.rich_output();
        let allowed = s.can_keep_format();
        let stamp = s.selected.ready().map(|v| (v.session, v.entry, v.revision));
        let mut switch = false;
        ui.row()
            .w_fill()
            .h(32)
            .items_center()
            .gap(6)
            .children(|ui| {
                if w >= 600. {
                    hint(ui, "输出格式");
                }
                ui.key(("format", stamp, rich, allowed), |ui| {
                    for (label, value) in [("纯文本", false), ("保留格式", true)] {
                        let button = ui
                            .button(label)
                            .small()
                            .aria_label(label)
                            .disabled(ime || s.busy() || (value && !allowed));
                        if (if rich == value {
                            button.primary()
                        } else {
                            button.outline()
                        })
                        .clicked()
                            && rich != value
                        {
                            switch = true;
                        }
                    }
                });
                let limit = html_limit_note(row);
                let note = if rich && w < 540. {
                    "HTML 和纯文本 · 仅复制"
                } else if rich {
                    "复制 HTML 和纯文本 · 不发送按键"
                } else if s.busy() {
                    "正在确认纯文本输出…"
                } else if let Some(limit) = limit.as_deref() {
                    limit
                } else if !cfg!(any(windows, target_os = "macos")) {
                    "此平台不支持保留 HTML 格式"
                } else if !allowed
                    && s.preview()
                        .is_some_and(|p| p.ready() && !p.has_steps() && !p.frozen)
                {
                    "HTML 未通过静态检查"
                } else if !allowed {
                    "当前预览仅支持纯文本输出"
                } else if w < 540. {
                    "含 HTML · 默认复制纯文本"
                } else {
                    "历史副本含 HTML · 默认复制纯文本"
                };
                ui.text(note)
                    .text_color(if allowed || s.busy() { MUTED } else { WARN })
                    .text_size(13)
                    .w_fill()
                    .line_height(15)
                    .tooltip(note);
            });
        if switch {
            ui.clear_focus();
            ui.take_key(Key::Enter);
            ui.take_key(Key::Space);
            s.set_rich_output(!rich);
            ui.request_repaint();
            s.wake();
        }
        switch
    }

    pub(super) fn rich_preview(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        w: f32,
        ime: bool,
        row: &Entry,
    ) {
        let Some(data) = row.inline() else {
            s.cards();
            return;
        };
        let Some(html) = data.html.as_deref() else {
            s.cards();
            return;
        };
        // The approved HTML is literal source. No HTML interpreter, web view,
        // URL resolution, or clipboard output from CPUI is involved.
        ui.scroll()
            .fill()
            .bg(WHITE)
            .rounded(12)
            .border(1, STROKE)
            .p(if w < 640. { 10 } else { 14 })
            .gap(8)
            .children(|ui| {
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    ui.text("纯文本备选").font_semibold().text_color(TEAL);
                    if let Some(app) = self.app_icons.source(ui, &row.origin) {
                        ui.image(&app.bitmap).size(21, 21);
                    }
                    ui.text(format!("{} · {}", cards::source(row), cards::age(row)))
                        .w_fill()
                        .truncate()
                        .text_size(13)
                        .text_color(MUTED);
                });
                text_excerpt(ui, &data.text, false);
                line(ui);
                ui.text(format!("HTML 源码 · {} 字节", html.len()))
                    .font_semibold()
                    .text_color(TEAL);
                text_excerpt(ui, html, true);
            });
        let note = if s.may_fill_empty() {
            "仅在剪贴板仍为空时复制富文本"
        } else if s.anchor_ready() {
            "仅静态显示源码 · 复制后自行粘贴"
        } else {
            "剪贴板未核对，请刷新重选"
        };
        self.preview_footer(ui, s, w, ime, s.message.unwrap_or(note));
    }
}

fn text_excerpt(ui: &mut Ui<'_>, text: &str, mono: bool) {
    let shown = cards::prefix(text, 16 * 1024);
    if shown.len() < text.len() {
        ui.text("预览前 16 KiB，复制使用全文")
            .w_fill()
            .text_color(WARN)
            .text_size(13);
    }
    let body = ui.text(shown).w_fill().line_height(21).text_size(15);
    if mono {
        body.mono();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_bitmaps_share_raster_bytes_and_do_not_survive_page_changes() {
        let data = || {
            Arc::new(Raster {
                width: 1,
                height: 1,
                rgba: Arc::from([11, 22, 33, 44]),
            })
        };
        let mut visible = Visible::default();
        let one = data();
        let previous = Arc::downgrade(&one);
        let two = data();
        let current = Arc::downgrade(&two);
        visible.begin();
        let bitmap = visible.reuse(one.clone()).unwrap();
        assert!(std::ptr::eq(bitmap.rgba(), &*one.rgba));
        visible.reuse(one).unwrap();
        visible.finish(true);
        assert_eq!(visible.0.len(), 1);
        visible.begin();
        visible.reuse(two).unwrap();
        visible.finish(true);
        assert!(previous.upgrade().is_none() && current.upgrade().is_some());
        visible.finish(false);
        assert!(current.upgrade().is_none());
    }
}
