//! T04/T05. Only unattached AppKit items and an in-process data provider.
//! Never open a pasteboard, publish an item or construct a desktop host.
use super::*;
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_app_kit::NSPasteboardItemDataProvider;
use objc2_foundation::NSObject;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

const TEXT: &str = "合成\n测试🧪";
const MARKUP: &str = "<p>合成<br>测试🧪</p>";

// The first row is red, half-transparent green, blue. Distinct rows expose
// upside-down thumbnails, and alpha distinguishes premultiplied output.
const PIXELS: [u8; 24] = [
    255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 255, 0, 255, 255, 255, 255, 255, 0, 255, 255, 0,
    255, 255,
];

pub(super) fn png() -> Vec<u8> {
    let raster = cpui::Bitmap::from_rgba(3, 2, PIXELS.to_vec()).unwrap();
    cpui::ClipboardImage::from_bitmap(&raster)
        .unwrap()
        .png()
        .to_vec()
}

// A single classic TIFF strip. Building it here avoids image files, an
// encoder dependency and a round trip through the decoder under test.
pub(super) fn tiff(orientation: u16) -> Vec<u8> {
    let mut bytes = b"II*\0\x08\0\0\0".to_vec();
    let tags: [(u16, u16, u32, u32); 12] = [
        (256, 4, 1, 3),
        (257, 4, 1, 2),
        (258, 3, 4, 158),
        (259, 3, 1, 1),
        (262, 3, 1, 2),
        (273, 4, 1, 166),
        (274, 3, 1, u32::from(orientation)),
        (277, 3, 1, 4),
        (278, 4, 1, 2),
        (279, 4, 1, PIXELS.len() as u32),
        (284, 3, 1, 1),
        (338, 3, 1, 2),
    ];
    bytes.extend_from_slice(&(tags.len() as u16).to_le_bytes());
    for (tag, ty, count, value) in tags {
        bytes.extend_from_slice(&tag.to_le_bytes());
        bytes.extend_from_slice(&ty.to_le_bytes());
        bytes.extend_from_slice(&count.to_le_bytes());
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.extend_from_slice(&[0, 0, 0, 0, 8, 0, 8, 0, 8, 0, 8, 0]);
    bytes.extend_from_slice(&PIXELS);
    bytes
}

pub(super) fn image_item(kind: ImageKind, bytes: &[u8]) -> Retained<NSPasteboardItem> {
    let item = NSPasteboardItem::new();
    let ty = NSString::from_str(image_type(kind).unwrap());
    assert!(item.setData_forType(&NSData::with_bytes(bytes), &ty));
    item
}

#[derive(Default)]
struct Requests {
    plain: AtomicUsize,
    html: AtomicUsize,
    unexpected: AtomicBool,
}

define_class!(
    // SAFETY: NSObject subclass with atomic counters only. The fixture
    // never retains the calling item or any AppKit callback argument.
    #[unsafe(super = NSObject)]
    #[name = "CliploomM0UnpublishedProvider"]
    #[ivars = Requests]
    struct Provider;

    unsafe impl NSObjectProtocol for Provider {}

    unsafe impl NSPasteboardItemDataProvider for Provider {
        #[unsafe(method(pasteboard:item:provideDataForType:))]
        fn provide(&self, board: Option<&NSPasteboard>, item: &NSPasteboardItem, ty: &NSString) {
            let requests = self.ivars();
            let body = if board.is_some() {
                requests.unexpected.store(true, SeqCst);
                return;
            } else if ty == ns_string!("public.utf8-plain-text") {
                requests.plain.fetch_add(1, SeqCst);
                TEXT
            } else if ty == ns_string!("public.html") {
                requests.html.fetch_add(1, SeqCst);
                MARKUP
            } else {
                requests.unexpected.store(true, SeqCst);
                return;
            };
            if !item.setData_forType(&NSData::with_bytes(body.as_bytes()), ty) {
                requests.unexpected.store(true, SeqCst);
            }
        }
    }
);

impl Provider {
    fn promised() -> (Retained<Self>, Retained<NSPasteboardItem>) {
        let this = Self::alloc().set_ivars(Requests::default());
        // SAFETY: standard NSObject initialization.
        let provider: Retained<Self> = unsafe { msg_send![super(this), init] };
        let item = NSPasteboardItem::new();
        let types = NSArray::from_slice(&[
            ns_string!("public.utf8-plain-text"),
            ns_string!("public.html"),
            ns_string!("public.png"),
            ns_string!("public.tiff"),
        ]);
        assert!(item.setDataProvider_forTypes(ProtocolObject::from_ref(&*provider), &types));
        (provider, item)
    }

    fn assert_requests(&self, plain: usize, html: usize) {
        assert!(!self.ivars().unexpected.load(SeqCst));
        assert_eq!(self.ivars().plain.load(SeqCst), plain);
        assert_eq!(self.ivars().html.load(SeqCst), html);
    }
}

#[test]
fn a_single_item_renders_only_the_requested_formats() {
    autoreleasepool(|_| {
        for html in [false, true] {
            let (provider, item) = Provider::promised();
            let data = read_items(&NSArray::from_slice(&[&*item]), html, None, || Ok(())).unwrap();
            assert_eq!(data.text, TEXT);
            assert_eq!(data.html.as_deref(), html.then_some(MARKUP));
            assert!(data.image.is_none());
            provider.assert_requests(1, usize::from(html));
        }
    });
}

#[test]
fn static_images_keep_original_bytes_and_decode_straight_rgba() {
    autoreleasepool(|_| {
        for (kind, bytes) in [(ImageKind::Tiff, tiff(1)), (ImageKind::Png, png())] {
            let item = image_item(kind, &bytes);
            let data = read_items(
                &NSArray::from_slice(&[&*item]),
                false,
                Some(kind),
                || Ok(()),
            )
            .unwrap();
            assert!(data.text.is_empty() && data.html.is_none());
            let picture = data.image.unwrap();
            assert_eq!(picture.kind, kind);
            assert_eq!((picture.width, picture.height), (3, 2));
            assert!(picture.bytes.as_ref() == bytes);
            let rendered = picture.render(320).unwrap();
            assert_eq!((rendered.width, rendered.height), (3, 2));
            assert_eq!(rendered.rgba.as_ref(), &PIXELS);
            let small = picture.render(2).unwrap();
            assert!(small.width <= 2 && small.height <= 2);
        }
        let rotated = Payload::picture(ImageKind::Tiff, tiff(6)).unwrap();
        let rendered = rotated.image.unwrap().render(960).unwrap();
        assert_eq!((rendered.width, rendered.height), (2, 3));
        assert_eq!(&rendered.rgba[..4], &PIXELS[12..16]);
    });
}

#[test]
fn tiff_limits_reject_extra_pages_bad_directories_and_excess_pixels() {
    let mut incomplete = tiff(1);
    incomplete.truncate(incomplete.len() - 1);
    assert_eq!(
        Payload::picture(ImageKind::Tiff, incomplete).err(),
        Some(Fault::Invalid)
    );
    let mut data = tiff(1);
    data[154..158].copy_from_slice(&190u32.to_le_bytes());
    assert_eq!(
        Payload::picture(ImageKind::Tiff, data).err(),
        Some(Fault::Unsupported)
    );
    let mut data = tiff(1);
    data[18..22].copy_from_slice(&4001u32.to_le_bytes());
    data[30..34].copy_from_slice(&4000u32.to_le_bytes());
    assert_eq!(
        Payload::picture(ImageKind::Tiff, data).err(),
        Some(Fault::TooLarge)
    );
    for malformed in [
        tiff(1)[..150].to_vec(),
        b"II*\0\xff\xff\xff\xff".to_vec(),
        png(),
    ] {
        assert_eq!(
            Payload::picture(ImageKind::Tiff, malformed).err(),
            Some(Fault::Invalid)
        );
    }
}

#[test]
fn multiple_image_strips_validate_every_span_before_decoding() {
    let mut data = tiff(1);
    // Split the existing raster at the row boundary. Move the offsets and
    // lengths to two external-to-the-directory arrays in this same buffer.
    data[114..118].copy_from_slice(&1u32.to_le_bytes());
    for (entry, values) in [(70, [166u32, 178]), (118, [12, 12])] {
        let table = data.len() as u32;
        data[entry + 4..entry + 8].copy_from_slice(&2u32.to_le_bytes());
        data[entry + 8..entry + 12].copy_from_slice(&table.to_le_bytes());
        for n in values {
            data.extend_from_slice(&n.to_le_bytes());
        }
    }
    let payload = Payload::picture(ImageKind::Tiff, data.clone()).unwrap();
    let raster = payload.image.unwrap().render(320).unwrap();
    assert_eq!(&*raster.rgba, &PIXELS);
    data[194..198].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(
        Payload::picture(ImageKind::Tiff, data).err(),
        Some(Fault::Invalid)
    );
}

#[test]
fn oversized_native_data_is_refused_before_image_inspection() {
    autoreleasepool(|_| {
        let item = image_item(ImageKind::Png, &vec![0; IMAGE_BYTES + 1]);
        let items = NSArray::from_slice(&[&*item]);
        assert_eq!(
            read_items(&items, false, Some(ImageKind::Png), || Ok(())).err(),
            Some(Fault::TooLarge)
        );
    });
}

#[test]
fn preferred_picture_type_does_not_downgrade_or_survive_revocation() {
    autoreleasepool(|_| {
        let item = image_item(ImageKind::Tiff, &tiff(1));
        assert!(item.setData_forType(&NSData::with_bytes(b"broken"), ns_string!("public.png")));
        let items = NSArray::from_slice(&[&*item]);
        assert!(read_items(&items, false, Some(ImageKind::Png), || Ok(())).is_err());
        assert_eq!(
            read_items(&items, false, Some(ImageKind::Tiff), || Ok(())).err(),
            Some(Fault::Changed)
        );
        let item = image_item(ImageKind::Tiff, &tiff(1));
        let items = NSArray::from_slice(&[&*item]);
        for stop in 0..3 {
            let calls = AtomicUsize::new(0);
            let result = read_items(&items, false, Some(ImageKind::Tiff), || {
                if calls.fetch_add(1, SeqCst) == stop {
                    Err(Fault::Expired)
                } else {
                    Ok(())
                }
            });
            assert_eq!(result.err(), Some(Fault::Expired));
        }
    });
}

#[test]
fn multiple_items_and_concealed_formats_never_render() {
    autoreleasepool(|_| {
        let (first, a) = Provider::promised();
        let (second, b) = Provider::promised();
        let both = NSArray::from_slice(&[&*a, &*b]);
        assert_eq!(
            read_items(&both, true, None, || Ok(())).err(),
            Some(Fault::Unsupported)
        );
        assert!(a.setData_forType(
            &NSData::with_bytes(b"1"),
            ns_string!("org.nspasteboard.ConcealedType")
        ));
        let one = NSArray::from_slice(&[&*a]);
        assert_eq!(
            read_items(&one, true, None, || Ok(())).err(),
            Some(Fault::Sensitive)
        );
        first.assert_requests(0, 0);
        second.assert_requests(0, 0);
    });
}

#[test]
fn a_missing_required_representation_does_not_return_a_partial_copy() {
    autoreleasepool(|_| {
        for (ty, body) in [(PLAIN, TEXT), (HTML, MARKUP)] {
            let item = NSPasteboardItem::new();
            assert!(item.setData_forType(
                &NSData::with_bytes(body.as_bytes()),
                &NSString::from_str(ty)
            ));
            let items = NSArray::from_slice(&[&*item]);
            assert_eq!(
                read_items(&items, true, None, || Ok(())).err(),
                Some(Fault::Unavailable)
            );
        }
    });
}

#[test]
fn revocation_and_generation_changes_discard_partial_results() {
    autoreleasepool(|_| {
        for (plain, html, fault) in [
            (0, 0, Fault::ReadDenied),
            (1, 0, Fault::Expired),
            (1, 1, Fault::Changed),
        ] {
            let (provider, item) = Provider::promised();
            let items = NSArray::from_slice(&[&*item]);
            let result = read_items(&items, true, None, || {
                let requests = provider.ivars();
                let total = requests.plain.load(SeqCst) + requests.html.load(SeqCst);
                if total >= plain + html {
                    Err(fault)
                } else {
                    Ok(())
                }
            });
            assert_eq!(result.err(), Some(fault));
            provider.assert_requests(plain, html);
        }
    });
}

#[test]
fn either_invalid_or_oversized_format_rejects_the_whole_item() {
    autoreleasepool(|_| {
        let bytes = vec![b'a'; FORMAT_LIMIT + 1];
        let both = |plain: &[u8], html: &[u8]| {
            let item = NSPasteboardItem::new();
            for (ty, data) in [(PLAIN, plain), (HTML, html)] {
                assert!(item.setData_forType(&NSData::with_bytes(data), &NSString::from_str(ty)));
            }
            read_items(&NSArray::from_slice(&[&*item]), true, None, || Ok(()))
        };
        let limit = &bytes[..FORMAT_LIMIT];
        assert_eq!(both(limit, limit).unwrap().size(), 2 * FORMAT_LIMIT);
        for (bad, expected) in [
            (&[0xff][..], Fault::Invalid),
            (&b"a\0b"[..], Fault::Invalid),
            (&bytes[..], Fault::TooLarge),
        ] {
            assert_eq!(both(bad, MARKUP.as_bytes()).err(), Some(expected));
            assert_eq!(both(TEXT.as_bytes(), bad).err(), Some(expected));
        }
    });
}
