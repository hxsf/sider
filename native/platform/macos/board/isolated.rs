//! Run only in a disposable, logged-in macOS test session with the named-board
//! opt-in below. The test build contains no fallback to the shared clipboard.
use super::*;
use std::sync::atomic::AtomicUsize;

impl Private {
    pub(super) fn publish(&self, text: &[u8], extra: Option<(&str, &[u8])>) {
        let item = NSPasteboardItem::new();
        let put = |ty: &str, bytes: &[u8]| {
            assert!(item.setData_forType(&NSData::with_bytes(bytes), &NSString::from_str(ty)));
        };
        put(PLAIN, text);
        if let Some((ty, value)) = extra {
            put(ty, value);
        }
        self.publish_items(&[&item]);
    }

    fn publish_items(&self, items: &[&NSPasteboardItem]) {
        let before = self.generation().unwrap();
        let objects: Vec<&ProtocolObject<dyn NSPasteboardWriting>> = items
            .iter()
            .map(|item| ProtocolObject::from_ref(*item))
            .collect();
        self.pasteboard().clearContents();
        assert!(
            self.pasteboard()
                .writeObjects(&NSArray::from_slice(&objects))
        );
        assert_ne!(self.generation().unwrap(), before);
        assert_eq!(
            self.pasteboard().pasteboardItems().unwrap().len(),
            items.len()
        );
    }
}

fn named_fixture() -> Private {
    assert!(
        std::env::var("CLIPLOOM_TEST_MACOS_PASTEBOARD").as_deref() == Ok("named-only"),
        "set CLIPLOOM_TEST_MACOS_PASTEBOARD=named-only to opt in"
    );
    Private::new().expect("unique private pasteboard")
}

#[test]
#[ignore = "requires macOS and CLIPLOOM_TEST_MACOS_PASTEBOARD=named-only"]
fn named_pasteboard_static_images() {
    use super::unpublished::{image_item, png, tiff};
    use crate::engine::{Intent, Verified, execute_io};

    autoreleasepool(|_| {
        let private = named_fixture();
        let board = private.adapter();
        let allow: Permit = Arc::new(|| true);
        let deny: Permit = Arc::new(|| false);
        for (kind, raw) in [(ImageKind::Png, png()), (ImageKind::Tiff, tiff(1))] {
            let item = image_item(kind, &raw);
            private.publish_items(&[&item]);
            let before = board.capture_metadata().unwrap();
            assert_eq!(before.image, Some(kind));
            assert!(!before.own && !before.text && !before.html && !before.sensitive);
            let payload = board.read(&before, &allow).unwrap();
            assert!(payload.text.is_empty() && payload.html.is_none());
            assert!(payload.image.as_ref().unwrap().bytes.as_ref() == raw);
            for mode in [WriteMode::Rule, WriteMode::ReplaceOld] {
                assert_eq!(
                    board.write(before.generation, &payload, mode, &allow),
                    Written::Rejected(Fault::Unsupported)
                );
            }
            assert_eq!(
                board.write(before.generation, &payload, WriteMode::User, &deny),
                Written::Rejected(Fault::Expired)
            );
            assert!(matches!(
                execute_io(
                    &*board,
                    before.generation,
                    Intent::Paste,
                    Some(&payload),
                    &allow
                ),
                Verified::Failed(Fault::Unsupported)
            ));
            assert_eq!(private.generation(), Some(before.generation));

            let Verified::Written(after) = execute_io(
                &*board,
                before.generation,
                Intent::Copy,
                Some(&payload),
                &allow,
            ) else {
                panic!("static image copy was not confirmed")
            };
            let own = board.capture_metadata().unwrap();
            assert_eq!(own.generation, after);
            assert_ne!(after, before.generation);
            assert!(own.own && !own.text && !own.html && !own.sensitive);
            assert_eq!(own.image, Some(kind));
            // The test can inspect its own publication. The production
            // verification path above uses only generation and type names.
            let native = private.pasteboard().pasteboardItems().unwrap();
            assert_eq!(native.len(), 1);
            let ty = NSString::from_str(image_type(kind).unwrap());
            let bytes = native.objectAtIndex(0).dataForType(&ty).unwrap();
            assert!(bytes.to_vec() == raw);

            // Repeating the same bytes externally must not inherit ownership.
            let external = image_item(kind, &raw);
            private.publish_items(&[&external]);
            assert!(!board.capture_metadata().unwrap().own);
            assert_eq!(board.read(&own, &allow).err(), Some(Fault::Changed));
            assert_eq!(
                board.write(after, &payload, WriteMode::User, &allow),
                Written::Rejected(Fault::Changed)
            );
        }

        let mixed = image_item(ImageKind::Tiff, &tiff(1));
        assert!(mixed.setData_forType(&NSData::with_bytes(&png()), ns_string!("public.png")));
        private.publish_items(&[&mixed]);
        let chosen = board.capture_metadata().unwrap();
        assert_eq!(chosen.image, Some(ImageKind::Png));
        assert_eq!(
            board.read(&chosen, &allow).unwrap().image.unwrap().kind,
            ImageKind::Png
        );

        private.publish(b"caption", Some((PNG, b"not an image")));
        let text = board.capture_metadata().unwrap();
        assert!(text.text && text.image.is_none());
        assert!(board.read(&text, &allow).unwrap() == Payload::plain("caption"));

        let hidden = image_item(ImageKind::Png, &png());
        assert!(hidden.setData_forType(
            &NSData::with_bytes(b"1"),
            ns_string!("org.nspasteboard.ConcealedType")
        ));
        private.publish_items(&[&hidden]);
        let denied = board.capture_metadata().unwrap();
        assert!(denied.sensitive);
        assert_eq!(board.read(&denied, &allow).err(), Some(Fault::Sensitive));
        assert_eq!(private.generation(), Some(denied.generation));
    });
}

#[test]
#[ignore = "requires macOS and CLIPLOOM_TEST_MACOS_PASTEBOARD=named-only"]
fn named_pasteboard_roundtrip() {
    autoreleasepool(|_| {
        let private = named_fixture();
        let board = private.adapter();
        let allow: Permit = Arc::new(|| true);
        let deny: Permit = Arc::new(|| false);
        let data = Payload {
            text: "合成样本\n🧪".into(),
            html: Some("<em>合成样本 🧪</em>".into()),
            image: None,
        };
        private.publish(b"seed", None);
        let start = board.capture_metadata().unwrap();
        assert_eq!(private.generation(), Some(start.generation));
        assert!(start.text && !start.html && !start.own);
        assert_eq!(start.origin, Origin::Unknown);
        assert_eq!(
            board.write(start.generation, &data, WriteMode::User, &deny),
            Written::Rejected(Fault::Expired)
        );
        assert_eq!(
            board.write(start.generation, &data, WriteMode::ReplaceOld, &allow),
            Written::Rejected(Fault::Unsupported)
        );
        assert_eq!(board.metadata().unwrap(), start);

        let outcome = board.write(start.generation, &data, WriteMode::User, &allow);
        let Written::Complete(after) = outcome else {
            panic!("unexpected named pasteboard result {outcome:?}");
        };
        let own = board.metadata().unwrap();
        assert_eq!(private.generation(), Some(after));
        assert_eq!(own.generation, after);
        assert!(own.own && own.text && own.html && !own.sensitive && !own.complete);
        assert!(matches!(board.read(&own, &deny), Err(Fault::Expired)));
        assert!(board.read(&own, &allow).unwrap() == data);

        // Stop even when the provider has already returned data and the
        // permit is revoked between the two representations.
        let checks = AtomicUsize::new(0);
        let revoke: Permit = Arc::new(move || checks.fetch_add(1, Ordering::SeqCst) < 4);
        assert!(matches!(board.read(&own, &revoke), Err(Fault::Expired)));

        private.publish(data.text.as_bytes(), None);
        assert!(matches!(board.read(&own, &allow), Err(Fault::Changed)));
        assert_eq!(
            board.write(after, &data, WriteMode::User, &allow),
            Written::Rejected(Fault::Changed)
        );
        let external = board.metadata().unwrap();
        assert!(!external.own && !external.html);
        let plain = board.read(&external, &allow).unwrap();
        assert_eq!(plain.text, data.text);
        assert!(plain.html.is_none());

        private.publish(b"masked", Some(("org.nspasteboard.ConcealedType", b"1")));
        let blocked = board.metadata().unwrap();
        assert!(blocked.sensitive);
        assert!(matches!(
            board.read(&blocked, &allow),
            Err(Fault::Sensitive)
        ));

        private.publish(b"valid", Some((HTML, &[0xff])));
        let bad_html = board.metadata().unwrap();
        assert!(bad_html.html);
        assert!(matches!(board.read(&bad_html, &allow), Err(Fault::Invalid)));

        drop(private);
        assert_eq!(board.metadata(), Err(Fault::Denied));
    });
}

#[test]
#[ignore = "requires macOS and CLIPLOOM_TEST_MACOS_PASTEBOARD=named-only"]
fn named_pasteboard_format_boundaries() {
    autoreleasepool(|_| {
        let private = named_fixture();
        let board = private.adapter();
        let allow: Permit = Arc::new(|| true);
        let rejected = |meta: &Meta, expected| {
            assert!(!meta.own);
            assert_eq!(board.read(meta, &allow).err(), Some(expected));
            assert_eq!(private.generation(), Some(meta.generation));
        };

        // Test the types AppKit actually advertises after publication. Two
        // items can advertise the same types as one dual-format item.
        let markup = NSPasteboardItem::new();
        assert!(
            markup.setData_forType(&NSData::with_bytes(b"<b>a</b>"), ns_string!("public.html"))
        );
        private.publish_items(&[&markup]);
        let html = board.capture_metadata().unwrap();
        assert!(html.html && !html.text);
        rejected(&html, Fault::Unsupported);

        let plain = NSPasteboardItem::new();
        assert!(plain.setData_forType(
            &NSData::with_bytes(b"a"),
            ns_string!("public.utf8-plain-text")
        ));
        let second = NSPasteboardItem::new();
        assert!(
            second.setData_forType(&NSData::with_bytes(b"<b>b</b>"), ns_string!("public.html"))
        );
        private.publish_items(&[&plain, &second]);
        let split = board.capture_metadata().unwrap();
        assert!(split.text && split.html);
        rejected(&split, Fault::Unsupported);

        // Check both the actual transport and its recovery after a rejection.
        let data = vec![b'x'; FORMAT_LIMIT + 1];
        for (text, html, fault) in [
            (&[0xff][..], &b"ok"[..], Fault::Invalid),
            (b"a\0b", b"ok", Fault::Invalid),
            (&data[..], b"ok", Fault::TooLarge),
            (b"ok", &data[..], Fault::TooLarge),
        ] {
            private.publish(text, Some((HTML, html)));
            let meta = board.capture_metadata().unwrap();
            assert!(meta.text && meta.html);
            let item = private
                .pasteboard()
                .pasteboardItems()
                .unwrap()
                .objectAtIndex(0);
            for (ty, expected) in [(PLAIN, text), (HTML, html)] {
                let raw = item.dataForType(&NSString::from_str(ty)).unwrap();
                assert!(raw.to_vec() == expected);
            }
            rejected(&meta, fault);
        }
        let limit = &data[..FORMAT_LIMIT];
        private.publish(limit, Some((HTML, limit)));
        let valid = board.capture_metadata().unwrap();
        assert!(valid.text && valid.html && !valid.own);
        let body = board.read(&valid, &allow).unwrap();
        assert!(body.text.as_bytes() == limit);
        assert!(body.html.is_some_and(|html| html.as_bytes() == limit));
        assert_eq!(private.generation(), Some(valid.generation));
    });
}
