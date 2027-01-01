//! Fit the actionable recovery state in the existing shelf footer. Keep the
//! full coordinator explanation available to accessibility and on hover.
use super::*;
use cliploom::platform::Fault;

pub(super) fn active(s: &State) -> Option<&'static str> {
    if s.demo || s.recording != Recording::Paused || s.library_note().is_some() {
        return None;
    }
    // Preserve receipt priority. On reopening after the original message
    // was consumed, permission failures may come from the capture notice.
    let note = s
        .message
        .or_else(|| s.capture_notice().map(|(note, _)| note))?;
    (matches!(
        note,
        State::INTERRUPTED_PAUSE | State::INTERRUPTED_MASK | State::RESET_MASK
    ) || note == Fault::ReadDenied.message()
        || note == Fault::ReadStalled.message())
    .then_some(note)
}

fn fit(full: &str, columns: usize) -> &str {
    if full.chars().count() <= columns {
        return full;
    }
    match full {
        State::INTERRUPTED_PAUSE if columns >= 10 => "异常退出，记录已暂停\n请核对后继续",
        State::INTERRUPTED_MASK if columns >= 10 => "异常退出，记录已暂停\n请重设遮盖词",
        State::INTERRUPTED_PAUSE if columns >= 7 => "上次异常退出\n已暂停，请核对",
        State::INTERRUPTED_MASK if columns >= 7 => "异常退出，暂停\n请重设遮盖词",
        State::INTERRUPTED_PAUSE => "异常暂停\n核对后继续",
        State::INTERRUPTED_MASK => "异常暂停\n重设遮盖词",
        State::RESET_MASK => "重设遮盖词\n再继续记录",
        note if note == Fault::ReadDenied.message() => "读取被拒\n记录已暂停",
        note if note == Fault::ReadStalled.message() && columns >= 8 => {
            "读取超时，已暂停\n请检查来源"
        }
        _ => "读取超时\n记录已暂停",
    }
}

pub(super) fn show(ui: &mut Ui<'_>, full: &str, size: i32, color: Color) {
    ui.column().fill().justify_center().children(|ui| {
        // Measure the space left after pagination, actions and gaps. CPUI
        // recomputes this within the frame on first layout and resize.
        let em = size as f32 * ui.theme().text_scale;
        let visible = fit(full, ((ui.available_width() - 3.) / em) as usize);
        let label = ui
            .text(visible)
            .w_fill()
            .text_size(size)
            .line_height(16)
            .text_color(color);
        if visible != full {
            label.aria_description(full).tooltip(full);
        }
    });
}
