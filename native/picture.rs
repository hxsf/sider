//! Approved single-image payloads. Platform adapters select one representation.
//! Decoders run away from the UI. They never fetch external resources.
#[cfg(any(windows, test))]
mod dib;
mod portable;
#[cfg(target_os = "macos")]
mod tiff;
use crate::platform::{Fault, Payload};
use std::sync::{Arc, Mutex};
pub const IMAGE_BYTES: usize = 12 * 1024 * 1024;
pub const MAX_PIXELS: usize = 16_000_000;
const MAX_SIDE: u32 = 32768;
const MAX_EDGE: u32 = 960;
static DECODE: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[repr(u8)]
pub enum ImageKind {
    Png = 1,
    Tiff = 2,
    Dib = 3,
    DibV5 = 4,
}
impl ImageKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Tiff => "TIFF",
            Self::Dib => "DIB",
            Self::DibV5 => "DIBV5",
        }
    }
    pub(crate) fn from_code(code: u8) -> Result<Self, Fault> {
        match code {
            1 => Ok(Self::Png),
            2 => Ok(Self::Tiff),
            3 => Ok(Self::Dib),
            4 => Ok(Self::DibV5),
            _ => Err(Fault::Invalid),
        }
    }
}

#[derive(PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Picture {
    pub kind: ImageKind,
    pub width: u32,
    pub height: u32,
    pub bytes: Arc<[u8]>,
}
pub struct Raster {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}
fn bounds(width: u32, height: u32) -> Result<(), Fault> {
    if width == 0 || height == 0 {
        return Err(Fault::Invalid);
    }
    if width > MAX_SIDE
        || height > MAX_SIDE
        || u64::from(width) * u64::from(height) > MAX_PIXELS as u64
    {
        return Err(Fault::TooLarge);
    }
    Ok(())
}
impl Picture {
    pub fn new(kind: ImageKind, mut bytes: Vec<u8>) -> Result<Arc<Self>, Fault> {
        if bytes.is_empty() {
            return Err(Fault::Invalid);
        }
        if bytes.len() > IMAGE_BYTES {
            return Err(Fault::TooLarge);
        }
        let (width, height, len) = match kind {
            ImageKind::Png => portable::inspect(&bytes)?,
            #[cfg(target_os = "macos")]
            ImageKind::Tiff => {
                let (w, h) = tiff::inspect(&bytes)?;
                (w, h, bytes.len())
            }
            #[cfg(any(windows, test))]
            ImageKind::Dib | ImageKind::DibV5 => dib::inspect(kind, &bytes)?,
            #[allow(unreachable_patterns)]
            _ => return Err(Fault::Unsupported),
        };
        bounds(width, height)?;
        if len == 0 || len > bytes.len() {
            return Err(Fault::Invalid);
        }
        bytes.truncate(len);
        Ok(Arc::new(Self {
            kind,
            width,
            height,
            bytes: bytes.into(),
        }))
    }
    pub fn validate(&self) -> Result<(), Fault> {
        bounds(self.width, self.height)?;
        if self.bytes.len() > IMAGE_BYTES {
            return Err(Fault::TooLarge);
        }
        if self.bytes.is_empty() {
            return Err(Fault::Invalid);
        }
        Ok(())
    }
    pub(crate) fn render(&self, edge: u32) -> Result<Raster, Fault> {
        if !(1..=MAX_EDGE).contains(&edge) {
            return Err(Fault::TooLarge);
        }
        // History admission and on-demand preview use separate worker lanes
        // but must never each hold a full-size decode buffer simultaneously.
        let _guard = DECODE.lock().map_err(|_| Fault::Unavailable)?;
        self.validate()?;
        let buf = match self.kind {
            ImageKind::Png => portable::render(self, edge)?,
            #[cfg(target_os = "macos")]
            ImageKind::Tiff => tiff::render(&self.bytes, edge)?,
            #[cfg(any(windows, test))]
            ImageKind::Dib | ImageKind::DibV5 => dib::render(self.kind, &self.bytes, edge)?,
            #[allow(unreachable_patterns)]
            _ => return Err(Fault::Unsupported),
        };
        if buf.width == 0
            || buf.height == 0
            || buf.width.max(buf.height) > edge
            || buf.rgba.len() != buf.width as usize * buf.height as usize * 4
        {
            return Err(Fault::Invalid);
        }
        Ok(buf)
    }
}
impl Payload {
    pub fn picture(kind: ImageKind, bytes: Vec<u8>) -> Result<Self, Fault> {
        Ok(Self {
            text: String::new(),
            html: None,
            image: Some(Picture::new(kind, bytes)?),
        })
    }
}

#[cfg(test)]
pub(crate) fn fixture() -> Payload {
    Payload::picture(ImageKind::Png, portable::fixture()).unwrap()
}

/// Hold the real decoder at a deterministic point, without a special delay
/// in the capture path or a timer-dependent oversized picture.
#[cfg(all(test, any(windows, target_os = "macos")))]
pub(crate) fn hold_decoder() -> std::sync::MutexGuard<'static, ()> {
    DECODE.lock().unwrap()
}
