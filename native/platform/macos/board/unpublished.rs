//! T04/T05. Only unattached AppKit items and an in-process data provider.
//! Never open a pasteboard, publish an item or construct a desktop host.
use super::*;
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_app_kit::NSPasteboardItemDataProvider;
use objc2_foundation::NSObject;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

const TEXT: &str = "合成\n测试🧪";
const MARKUP: &str = "<p>合成<br>测试🧪</p>";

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
            let data = read_items(&NSArray::from_slice(&[&*item]), html, || Ok(())).unwrap();
            assert_eq!(data.text, TEXT);
            assert_eq!(data.html.as_deref(), html.then_some(MARKUP));
            provider.assert_requests(1, usize::from(html));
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
            read_items(&both, true, || Ok(())).err(),
            Some(Fault::Unsupported)
        );
        assert!(a.setData_forType(
            &NSData::with_bytes(b"1"),
            ns_string!("org.nspasteboard.ConcealedType")
        ));
        let one = NSArray::from_slice(&[&*a]);
        assert_eq!(
            read_items(&one, true, || Ok(())).err(),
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
                read_items(&items, true, || Ok(())).err(),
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
            let result = read_items(&items, true, || {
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
            read_items(&NSArray::from_slice(&[&*item]), true, || Ok(()))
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
