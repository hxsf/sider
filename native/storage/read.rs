//! Read-only, cancellable work on the same connection as the library owner.
//! Slice results are returned only for the exact still-authorized request.
use super::*;
use crate::{model::Entry, picture::Picture};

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
    Found(Vec<u64>),
    Compatible(bool),
}

impl Read {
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
                let size = rows.iter().map(|r| r.text_bytes()).sum::<usize>();
                if size > READ_BYTES {
                    return Err(Error::Refused(Fault::TooLarge));
                }
                Ok(size + query.len())
            }
        }
    }
}
