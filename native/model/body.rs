//! A shelf can show a bounded excerpt, but only a complete Payload can be
//! submitted or transformed. Stored summaries have no implicit dereference.
use super::{Entry, FORMAT_LIMIT, Fault, Payload};
use crate::picture::{IMAGE_BYTES, ImageKind, MAX_PIXELS, Picture};
use std::sync::Arc;

pub const EXCERPT_BYTES: usize = 512;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PictureMeta {
    pub kind: ImageKind,
    pub width: u32,
    pub height: u32,
    pub encoded_bytes: usize,
}
impl From<&Picture> for PictureMeta {
    fn from(p: &Picture) -> Self {
        Self {
            kind: p.kind,
            width: p.width,
            height: p.height,
            encoded_bytes: p.bytes.len(),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct StoredSummary {
    pub(crate) key: u64,
    pub(crate) protected: bool,
    pub(crate) prefix: String,
    pub(crate) text_bytes: usize,
    pub(crate) html_bytes: Option<usize>,
    pub(crate) picture: Option<PictureMeta>,
    pub(crate) candidate_crc: u32,
    complete: Option<Arc<Payload>>,
}

#[derive(Clone, PartialEq, Eq)]
pub enum HistoryBody {
    Resident(Arc<Payload>),
    Stored(StoredSummary),
}

fn prefix(text: &str) -> &str {
    &text[..text.floor_char_boundary(EXCERPT_BYTES.min(text.len()))]
}

impl StoredSummary {
    pub(crate) fn new(key: u64, protected: bool, data: &Payload) -> Self {
        Self {
            key,
            protected,
            prefix: prefix(&data.text).to_owned(),
            text_bytes: data.text.len(),
            html_bytes: data.html.as_ref().map(String::len),
            picture: data.image.as_deref().map(Into::into),
            candidate_crc: Self::candidate(data),
            complete: (data.text.len() <= EXCERPT_BYTES
                && data.html.is_none()
                && data.image.is_none())
            .then(|| Arc::new(data.clone())),
        }
    }

    // A candidate index only. Equality for storage is ALWAYS an exact
    // comparison of the individual representations, including image format.
    pub(crate) fn candidate(data: &Payload) -> u32 {
        let mut digest = crc32fast::Hasher::new();
        digest.update(data.text.as_bytes());
        if let Some(html) = &data.html {
            digest.update(html.as_bytes());
        }
        if let Some(image) = &data.image {
            digest.update(&image.bytes);
        }
        digest.finalize()
    }

    pub(crate) fn from_columns(
        key: u64,
        protected: bool,
        prefix: String,
        text_bytes: usize,
        html_bytes: Option<usize>,
        picture: Option<PictureMeta>,
        candidate_crc: u32,
    ) -> Result<Arc<HistoryBody>, Fault> {
        let mut meta = Self {
            key,
            protected,
            prefix,
            text_bytes,
            html_bytes,
            picture,
            candidate_crc,
            complete: None,
        };
        meta.validate()?;
        if text_bytes <= EXCERPT_BYTES && html_bytes.is_none() && picture.is_none() {
            let data = Arc::new(Payload::plain(meta.prefix.clone()));
            if Self::candidate(&data) != candidate_crc {
                return Err(Fault::Invalid);
            }
            meta.complete = Some(data);
        }
        Ok(Arc::new(HistoryBody::Stored(meta)))
    }

    pub(crate) fn matches(&self, data: &Payload) -> bool {
        self.text_bytes == data.text.len()
            && self.html_bytes == data.html.as_ref().map(String::len)
            && self.picture == data.image.as_deref().map(Into::into)
            && self.prefix == prefix(&data.text)
            && self.candidate_crc == Self::candidate(data)
    }

    fn validate(&self) -> Result<(), Fault> {
        if self.key == 0
            || self.key > i64::MAX as u64
            || self.prefix.contains('\0')
            || self.complete.is_some()
                && (self.text_bytes > EXCERPT_BYTES
                    || self.html_bytes.is_some()
                    || self.picture.is_some())
            || self.prefix.len() > self.text_bytes.min(EXCERPT_BYTES)
            || self.text_bytes <= EXCERPT_BYTES && self.prefix.len() != self.text_bytes
            || self.text_bytes > EXCERPT_BYTES && self.prefix.len() < EXCERPT_BYTES - 3
            || self.text_bytes > FORMAT_LIMIT
            || self.html_bytes.is_some_and(|n| n > FORMAT_LIMIT)
            || self.protected && (self.html_bytes.is_some() || self.picture.is_some())
        {
            return Err(Fault::Invalid);
        }
        if let Some(pic) = self.picture {
            if self.text_bytes != 0
                || self.html_bytes.is_some()
                || pic.encoded_bytes == 0
                || pic.encoded_bytes > IMAGE_BYTES
                || pic.width == 0
                || pic.height == 0
                || pic.width > 32_768
                || pic.height > 32_768
                || u64::from(pic.width) * u64::from(pic.height) > MAX_PIXELS as u64
            {
                return Err(Fault::Invalid);
            }
        } else if self.text_bytes == 0 {
            return Err(Fault::Invalid);
        }
        Ok(())
    }
}

impl HistoryBody {
    pub fn resident(data: Payload) -> Arc<Self> {
        Arc::new(Self::Resident(Arc::new(data)))
    }
    pub fn size(&self) -> usize {
        match self {
            Self::Resident(data) => data.size(),
            Self::Stored(s) => {
                s.text_bytes
                    + s.html_bytes.unwrap_or_default()
                    + s.picture.map_or(0, |pic| pic.encoded_bytes)
            }
        }
    }
    pub(super) fn validate(&self) -> Result<(), Fault> {
        match self {
            Self::Resident(data) => data.validate(),
            Self::Stored(s) => s.validate(),
        }
    }
}

impl Entry {
    pub fn excerpt(&self) -> &str {
        match self.data.as_ref() {
            HistoryBody::Resident(data) => prefix(&data.text),
            HistoryBody::Stored(s) => &s.prefix,
        }
    }
    pub fn text_bytes(&self) -> usize {
        match self.data.as_ref() {
            HistoryBody::Resident(data) => data.text.len(),
            HistoryBody::Stored(s) => s.text_bytes,
        }
    }
    pub fn html_bytes(&self) -> Option<usize> {
        match self.data.as_ref() {
            HistoryBody::Resident(data) => data.html.as_ref().map(String::len),
            HistoryBody::Stored(s) => s.html_bytes,
        }
    }
    pub fn has_html(&self) -> bool {
        self.html_bytes().is_some()
    }
    pub fn picture_meta(&self) -> Option<PictureMeta> {
        match self.data.as_ref() {
            HistoryBody::Resident(data) => data.image.as_deref().map(Into::into),
            HistoryBody::Stored(s) => s.picture,
        }
    }
    pub fn inline(&self) -> Option<&Arc<Payload>> {
        match self.data.as_ref() {
            HistoryBody::Resident(data) => Some(data),
            HistoryBody::Stored(s) => s.complete.as_ref(),
        }
    }
    pub fn size(&self) -> usize {
        self.data.size()
    }
    pub fn content_key(&self) -> Option<u64> {
        match self.data.as_ref() {
            HistoryBody::Resident(_) => None,
            HistoryBody::Stored(s) => Some(s.key),
        }
    }
    /// Hydration is local to the selection. The shared history remains compact.
    pub fn hydrated(&self, data: Arc<Payload>) -> Result<Self, Fault> {
        self.validate_metadata()?;
        data.validate()?;
        if let Some(old) = self.inline() {
            return if old == &data {
                Ok(self.clone())
            } else {
                Err(Fault::Invalid)
            };
        }
        let HistoryBody::Stored(s) = self.data.as_ref() else {
            return Err(Fault::Invalid);
        };
        if self.protected != s.protected || !s.matches(&data) {
            return Err(Fault::Invalid);
        }
        let mut summary = s.clone();
        summary.complete = Some(data);
        Ok(Self {
            data: Arc::new(HistoryBody::Stored(summary)),
            ..self.clone()
        })
    }
}
