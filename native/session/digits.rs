//! A number may commit only a previously presented, lossless plain-text
//! candidate. A new target, selection, generation or display is a new choice.
use super::*;

#[derive(Clone, Copy, Eq, PartialEq, Debug)]
pub struct CardPaste {
    number: u8,
    scope: u64,
    panel: u64,
    selected: Option<ViewKey>,
    entry: u64,
    committed: u64,
    target: u64,
    generation: u64,
    policy: u64,
    rules: u64,
}

fn trigger(number: u8) -> Option<Key> {
    if !(1..=9).contains(&number) {
        return None;
    }
    Key::new(
        if cfg!(target_os = "macos") {
            Key::CMD
        } else {
            Key::CTRL
        },
        char::from(b'0' + number),
    )
    .ok()
}

impl<H: Host> Session<H> {
    /// A registered global chord belongs to its native entry point, even
    /// when a local key event also reaches the focused panel.
    pub fn card_digit_available(&self, number: u8) -> bool {
        trigger(number)
            .is_some_and(|key| Some(key) != self.panel_key && Some(key) != self.direct_key)
    }

    pub fn awaiting_card_release(&self) -> bool {
        self.operation
            .as_ref()
            .is_some_and(|op| op.ticket.numbered() && matches!(op.step, Step::AwaitPanelRelease(_)))
    }
    /// Check shared conditions once for the fully visible page, without a
    /// second body read. A missing probe always leaves selection available.
    pub fn card_pastes(&self, page: &[u64; 9]) -> [Option<CardPaste>; 9] {
        let none = [None; 9];
        if self.screen != Screen::Cards
            || self.demo
            || !self.visible
            || self.locked
            || self.quit
            || self.busy()
            || self.is_draft()
            || self.editing_copy()
            || self.trying_template()
            || self.in_archive()
            || !self.query.is_empty()
            || self.searching()
            || self.recording != Recording::On
            || !self.primed()
            || self.capture_issue.is_some()
            || !self.send_enabled
            || self.rich_output()
            || self.preview().is_some()
            || self.mask_reset_required
            || self.storage_busy()
            || self.is_saving()
            || self.updating_rules()
            || self.updating_templates()
            || self.has_paste_rules()
            || self.workers.events.pending_panel_close()
            || self.field.is_some()
        {
            return none;
        }
        let (Some(host), Some(target), Some(generation)) = (&self.host, &self.target, self.anchor)
        else {
            return none;
        };
        if !host.can_check_digits()
            || !self.can_send()
            || host.current_generation() != Some(generation)
            || !self.primed()
        {
            return none;
        }
        let policy = self.epoch().current();
        std::array::from_fn(|i| {
            let number = (i + 1) as u8;
            if !self.card_digit_available(number) {
                return None;
            }
            let id = page[i];
            if id == 0 || !self.matches.contains(&id) {
                return None;
            }
            let row = self.history.get(id)?;
            if row.protected
                || !row.applied.is_empty()
                || row.has_html()
                || row.picture_meta().is_some()
            {
                return None;
            }
            // A summary alone is never approved. Only a complete plain
            // payload, resident without a preview conversion, qualifies.
            let data = row.inline()?;
            if data.text.is_empty() || data.text.len() > crate::model::EXCERPT_BYTES {
                return None;
            }
            Some(CardPaste {
                number,
                scope: self.scope,
                panel: self.visible_serial,
                selected: self.selected.ready(),
                entry: id,
                committed: row.committed,
                target: target.token,
                generation,
                policy,
                rules: self.rules().revision,
            })
        })
    }

    /// Called only by the CPUI card shortcut with matching native evidence.
    /// Failure does not degrade into a different write or a second attempt.
    pub fn paste_card(&mut self, choice: CardPaste) -> Result<(), Fault> {
        let i = usize::from(choice.number - 1);
        let mut page = [0; 9];
        page[i] = choice.entry;
        if self.card_pastes(&page)[i] != Some(choice) {
            return Err(Fault::Expired);
        }
        let key = trigger(choice.number).ok_or(Fault::Unsupported)?;
        let release = self
            .host
            .as_ref()
            .and_then(|h| h.digit_release(key))
            .ok_or(Fault::Unavailable)?;
        if self.selected.entry() != Some(choice.entry) {
            self.select(choice.entry);
        }
        let view = self
            .selected
            .ready()
            .filter(|v| v.entry == choice.entry)
            .ok_or(Fault::Expired)?;
        if self.scope != choice.scope
            || self.anchor != Some(choice.generation)
            || self.epoch().current() != choice.policy
            || self.target.as_ref().map(|t| t.token) != Some(choice.target)
            || self.host.as_ref().and_then(Host::current_generation) != Some(choice.generation)
            || self.has_paste_rules()
            || !self.primed()
        {
            return Err(Fault::Expired);
        }
        self.submit_selected(Intent::Paste, view, false, Some(release))
    }
}
