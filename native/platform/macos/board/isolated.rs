//! Run only in a disposable, logged-in macOS test session with the named-board
//! opt-in below. The test build contains no fallback to the shared clipboard.
use super::*;
use std::sync::atomic::AtomicUsize;

struct Private(Retained<NSPasteboard>);

impl Drop for Private {
    fn drop(&mut self) {
        self.0.clearContents();
        // SAFETY: the documented oneway void method unregisters precisely the
        // temporary board returned by pasteboardWithUniqueName. objc2-app-kit
        // omits the declaration because of its oneway qualifier.
        unsafe {
            let _: () = objc2::msg_send![&*self.0, releaseGlobally];
        }
    }
}

impl Private {
    fn publish(&self, text: &[u8], extra: Option<(&str, &[u8])>) {
        let item = NSPasteboardItem::new();
        let put = |ty: &str, bytes: &[u8]| {
            assert!(item.setData_forType(&NSData::with_bytes(bytes), &NSString::from_str(ty)));
        };
        put(PLAIN, text);
        if let Some((ty, value)) = extra {
            put(ty, value);
        }
        let obj: &ProtocolObject<dyn NSPasteboardWriting> = ProtocolObject::from_ref(&*item);
        self.0.clearContents();
        assert!(self.0.writeObjects(&NSArray::from_slice(&[obj])));
    }
}

#[test]
#[ignore = "requires macOS and CLIPLOOM_TEST_MACOS_PASTEBOARD=named-only"]
fn named_pasteboard_roundtrip() {
    assert!(
        std::env::var("CLIPLOOM_TEST_MACOS_PASTEBOARD").as_deref() == Ok("named-only"),
        "set CLIPLOOM_TEST_MACOS_PASTEBOARD=named-only to opt in"
    );
    autoreleasepool(|_| {
        let private = Private(NSPasteboard::pasteboardWithUniqueName());
        let name = private.0.name().to_string();
        assert!(!name.is_empty());
        let board = Board {
            test_name: Some(name),
            ..Board::default()
        };
        let allow: Permit = Arc::new(|| true);
        let deny: Permit = Arc::new(|| false);
        let data = Payload {
            text: "合成样本\n🧪".into(),
            html: Some("<em>合成样本 🧪</em>".into()),
        };
        private.publish(b"seed", None);
        let start = board.capture_metadata().unwrap();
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
    });
}
