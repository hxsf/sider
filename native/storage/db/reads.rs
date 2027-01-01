//! Detail reads and search slices execute on the owning worker. These
//! results cannot grant a submission or cause an after-save event.
use super::{Database, Entry, Error, HistoryBody, Origin, Payload, summary};
use crate::{
    model::StoredSummary,
    platform::{Fault, Permit},
    runtime::fold_search,
    storage::{Read, ReadResult},
};
use std::{collections::HashMap, sync::Arc};

fn read_fault(e: Error) -> Fault {
    match e {
        Error::Refused(f) => f,
        Error::Invalid => Fault::Invalid,
        Error::Cancelled => Fault::Expired,
        _ => Fault::Unavailable,
    }
}

fn meta(entry: &Entry) -> Result<&StoredSummary, Fault> {
    match entry.data.as_ref() {
        HistoryBody::Stored(s) if s.protected == entry.protected => Ok(s),
        _ => Err(Fault::Invalid),
    }
}

impl Database {
    pub(in crate::storage) fn existing(
        &self,
        data: &Payload,
        protected: bool,
    ) -> Result<Option<Arc<HistoryBody>>, Error> {
        data.validate()?;
        if protected && (data.html.is_some() || data.image.is_some()) {
            return Err(Error::Refused(Fault::Sensitive));
        }
        let Some(key) = summary::existing(&self.db, data, protected)? else {
            return Ok(None);
        };
        let row = self
            .state
            .history
            .stored_rows()
            .into_iter()
            .find(|r| r.content_key() == Some(key) && r.protected == protected)
            .ok_or(Error::Invalid)?;
        if !meta(&row).map_err(|_| Error::Invalid)?.matches(data) {
            return Err(Error::Invalid);
        }
        Ok(Some(row.data.clone()))
    }

    fn current(&self, expected: &Entry) -> Option<&Arc<Entry>> {
        let row = self.state.history.get(expected.id)?;
        (row.committed == expected.committed
            && row.content_key() == expected.content_key()
            && row.protected == expected.protected)
            .then_some(row)
    }

    fn load_text(&self, row: &Entry, short: bool) -> Result<String, Fault> {
        if row.picture_meta().is_some() {
            return Err(Fault::Unsupported);
        }
        if let Some(data) = row.inline() {
            return Ok(data.text.clone());
        }
        summary::plain(&self.db, meta(row)?, short).map_err(read_fault)
    }

    pub(in crate::storage) fn read(
        &self,
        request: Read,
        valid: &Permit,
    ) -> Result<ReadResult, Fault> {
        request.cost().map_err(read_fault)?;
        let check = || if valid() { Ok(()) } else { Err(Fault::Expired) };
        check()?;
        // Compare every live member with the owner's immutable metadata
        // before reading even the first body against the reserved budget.
        if let Read::Search(rows, _) | Read::Mask(rows, _) = &request
            && rows.iter().any(|expected| {
                self.current(expected)
                    .is_some_and(|row| row.text_bytes() != expected.text_bytes())
            })
        {
            return Err(Fault::Invalid);
        }
        let result = match request {
            Read::Detail(ref expected) => {
                let row = self.current(expected).ok_or(Fault::Expired)?;
                let loaded = if row.inline().is_some() {
                    row.clone()
                } else {
                    let current = meta(row)?;
                    let (payload, protected) =
                        summary::payload(&self.db, current.key, true).map_err(read_fault)?;
                    if row.protected != protected {
                        return Err(Fault::Invalid);
                    }
                    check()?;
                    Arc::new(row.hydrated(Arc::new(payload))?)
                };
                self.current(expected).ok_or(Fault::Expired)?;
                ReadResult::Detail(loaded)
            }
            Read::Thumbnail(ref expected) => {
                let row = self.current(expected).ok_or(Fault::Expired)?;
                let current = meta(row)?;
                if current.picture.is_none() || row.protected {
                    return Err(Fault::Unsupported);
                }
                let pic = summary::picture(&self.db, current.key)
                    .map_err(read_fault)?
                    .ok_or(Fault::Invalid)?;
                if !current.matches(&Payload {
                    text: String::new(),
                    html: None,
                    image: Some(pic.clone()),
                }) {
                    return Err(Fault::Invalid);
                }
                self.current(expected).ok_or(Fault::Expired)?;
                ReadResult::Thumbnail(pic)
            }
            Read::Field(ref expected) => {
                let row = self.current(expected).ok_or(Fault::Expired)?;
                let text = self.load_text(row, true)?;
                self.current(expected).ok_or(Fault::Expired)?;
                ReadResult::Field(
                    text.chars()
                        .take(256)
                        .map(|c| if c.is_control() { ' ' } else { c })
                        .collect(),
                )
            }
            Read::Search(rows, query) => {
                #[cfg(test)]
                let before = summary::reads();
                let needle = fold_search(&query);
                let mut found = Vec::new();
                let mut misses = Vec::new();
                let mut checked = HashMap::new();
                for expected in rows {
                    check()?;
                    let Some(row) = self.current(&expected) else {
                        continue;
                    };
                    let name = match &row.origin {
                        Origin::Verified(s) | Origin::Inferred(s) => s.as_str(),
                        Origin::Manual => "手动录入",
                        _ => "",
                    };
                    let label = row.origin.application_name();
                    let app_match = fold_search(name).contains(&needle)
                        || label != name && fold_search(label).contains(&needle);
                    let hit = if app_match || row.picture_meta().is_some() {
                        app_match
                    } else {
                        let key = Read::search_key(row)?;
                        if let Some(&known) = checked.get(&key) {
                            known
                        } else {
                            let text = self.load_text(row, false)?;
                            check()?;
                            let hit = fold_search(&text).contains(&needle);
                            checked.insert(key, hit);
                            hit
                        }
                    };
                    if self.current(&expected).is_none() {
                        continue;
                    }
                    if hit {
                        found.push(row.id);
                    } else if row.inline().is_none() && row.picture_meta().is_none() {
                        // Both the event's source and its approved text missed.
                        misses.push((row.id, Arc::downgrade(row)));
                    }
                }
                ReadResult::Found {
                    ids: found,
                    misses,
                    #[cfg(test)]
                    reads: {
                        let after = summary::reads();
                        std::array::from_fn(|i| after[i] - before[i])
                    },
                }
            }
            Read::Mask(rows, mask) => {
                let mut tested = std::collections::HashSet::new();
                let mut ok = !mask.is_empty();
                for expected in rows {
                    check()?;
                    let row = self.current(&expected).ok_or(Fault::Expired)?;
                    if !row.protected
                        || row.has_html()
                        || row.picture_meta().is_some()
                        || tested.insert(meta(row)?.key)
                            && self.load_text(row, false)?.contains(&mask)
                    {
                        ok = false;
                        break;
                    }
                }
                ReadResult::Compatible(ok)
            }
        };
        check()?;
        Ok(result)
    }
}
