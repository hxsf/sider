//! Read-only, cancellable work on the same connection as the library owner.
//! Slice results are returned only for the exact still-authorized request.
use super::*;
use crate::{model::Entry, picture::Picture};
use std::collections::HashMap;

pub(crate) const READ_ROWS: usize = 32;
pub(crate) const READ_BYTES: usize = crate::platform::FORMAT_LIMIT;
pub(crate) const READ_PENDING: usize = 3;

pub(crate) enum Read {
    Detail(Arc<Entry>),
    Field(Arc<Entry>),
    Thumbnail(Arc<Entry>),
    Search(Vec<Arc<Entry>>, String),
    Mask(Vec<Arc<Entry>>, String),
}

pub(crate) enum ReadResult {
    Detail(Arc<Entry>),
    Field(String),
    Thumbnail(Arc<Picture>),
    Found {
        ids: Vec<u64>,
        // A missing, expired or replaced event is not a proven miss. Weak
        // identity keeps neither the payload nor the source label alive.
        misses: Vec<(u64, std::sync::Weak<Entry>)>,
        #[cfg(test)]
        reads: [usize; 3],
    },
    Compatible(bool),
}

impl Read {
    pub(super) fn search_key(row: &Entry) -> Result<(u64, bool), Fault> {
        let HistoryBody::Stored(meta) = row.data.as_ref() else {
            return Err(Fault::Invalid);
        };
        if meta.key == 0 || meta.protected != row.protected {
            return Err(Fault::Invalid);
        }
        Ok((meta.key, meta.protected))
    }

    // Admission and the coordinator must agree on the same prefix of events.
    // A search reuses only a match bit for immutable content within this slice.
    // Mask verification retains its independent, per-event byte limit.
    pub(crate) fn scan_prefix<'a>(
        rows: impl Iterator<Item = &'a Arc<Entry>>,
        mask: bool,
    ) -> Result<(usize, usize), Fault> {
        let mut charged = HashMap::new();
        let (mut count, mut bytes) = (0, 0);
        for row in rows.take(READ_ROWS) {
            let mut size = row.text_bytes();
            if !mask && let Some(previous) = charged.insert(Self::search_key(row)?, size) {
                if previous != size {
                    return Err(Fault::Invalid);
                }
                size = 0;
            }
            if size > READ_BYTES - bytes {
                break;
            }
            count += 1;
            bytes += size;
        }
        Ok((count, bytes))
    }

    pub(super) fn cost(&self) -> Result<usize, Error> {
        match self {
            Self::Detail(entry) => Ok(entry.size()),
            Self::Field(entry) => Ok(entry.text_bytes()),
            Self::Thumbnail(entry) => entry
                .picture_meta()
                .map(|m| m.encoded_bytes)
                .ok_or(Error::Refused(Fault::Unsupported)),
            Self::Search(rows, query) | Self::Mask(rows, query) => {
                if rows.len() > READ_ROWS || query.len() > READ_BYTES {
                    return Err(Error::Refused(Fault::TooLarge));
                }
                let (count, size) = Self::scan_prefix(rows.iter(), matches!(self, Self::Mask(..)))?;
                if count != rows.len() {
                    return Err(Error::Refused(Fault::TooLarge));
                }
                Ok(size + query.len())
            }
        }
    }
}
