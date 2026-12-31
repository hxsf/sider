//! Presentation only. Resolve a single observed app through Launch Services.
//! Keep Cocoa objects on the icon worker and return only straight sRGB pixels.
use objc2::rc::{Retained, autoreleasepool};
use objc2_app_kit::{NSRunningApplication, NSWorkspace};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo, CGInterpolationQuality, kCGColorSpaceSRGB,
};
use objc2_foundation::{
    NSArray, NSBundle, NSCopying, NSNumber, NSString, NSURL, NSURLIsApplicationKey,
    NSURLVolumeIsLocalKey, ns_string,
};
use std::path::{Component, Path};

const SIDE: usize = 64;

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name == name.trim()
        && !name.starts_with(['.', '~'])
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

fn identifier(name: &str) -> Option<&str> {
    let id = match name {
        "Terminal" | "终端" | "終端機" => "com.apple.Terminal",
        "TextEdit" | "文本编辑" | "文字編輯" => "com.apple.TextEdit",
        "Finder" | "访达" => "com.apple.finder",
        "Safari" => "com.apple.Safari",
        "Notes" | "备忘录" | "備忘錄" => "com.apple.Notes",
        "Preview" | "预览" | "預覽程式" => "com.apple.Preview",
        _ if name.contains('.')
            && name.split('.').all(|part| {
                !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            }) =>
        {
            name
        }
        _ => return None,
    };
    Some(id)
}

fn local_app_path(url: &NSURL) -> Option<Retained<NSString>> {
    if !url.isFileURL()
        || url
            .host()
            .is_some_and(|host| !host.is_empty() && *host != *ns_string!("localhost"))
    {
        return None;
    }
    let file = url.path()?;
    let name = file.to_string();
    let path = Path::new(&name);
    if !path.is_absolute()
        || name.starts_with("//")
        || path.extension()? != "app"
        || path.components().any(|p| matches!(p, Component::ParentDir))
        || ["/Network", "/net", "/automount"]
            .iter()
            .any(|p| path.starts_with(p))
    {
        return None;
    }
    // SAFETY: these are immutable NSURL resource names exported by Foundation.
    let flags = unsafe { [NSURLVolumeIsLocalKey, NSURLIsApplicationKey] };
    // Establish local storage before asking about the application package.
    for flag in flags {
        let props = url
            .resourceValuesForKeys_error(&NSArray::from_slice(&[flag]))
            .ok()?;
        if !props
            .objectForKey(flag)?
            .downcast_ref::<NSNumber>()?
            .boolValue()
        {
            return None;
        }
    }
    Some(file)
}

fn application(workspace: &NSWorkspace, name: &str) -> Option<Retained<NSString>> {
    if let Some(id) = identifier(name) {
        let bundle = NSString::from_str(id);
        let url = workspace
            .URLForApplicationWithBundleIdentifier(&bundle)
            .or_else(|| {
                NSRunningApplication::runningApplicationsWithBundleIdentifier(&bundle)
                    .firstObject()?
                    .bundleURL()
            })?;
        let path = local_app_path(&url)?;
        let actual = NSBundle::bundleWithURL(&url)?.bundleIdentifier()?;
        return actual.to_string().eq_ignore_ascii_case(id).then_some(path);
    }
    let label = NSString::from_str(name);
    let path = registered_name(workspace, &label)?;
    named_app_path(&label, &path)
}

// Targets can carry a localized label alone. Let Launch Services resolve
// it without constructing paths or enumerating installed/running apps.
fn registered_name(workspace: &NSWorkspace, label: &NSString) -> Option<Retained<NSString>> {
    #[allow(
        deprecated,
        reason = "NSWorkspace has no replacement for a name-only lookup"
    )]
    workspace.fullPathForApplication(label)
}

fn named_app_path(label: &NSString, path: &NSString) -> Option<Retained<NSString>> {
    let url = NSURL::fileURLWithPath_isDirectory(path, true);
    let path = local_app_path(&url)?;
    let bundle = NSBundle::bundleWithURL(&url)?;
    let exact = [
        ns_string!("CFBundleDisplayName"),
        ns_string!("CFBundleName"),
    ]
    .into_iter()
    .any(|key| {
        bundle
            .objectForInfoDictionaryKey(key)
            .and_then(|value| value.downcast::<NSString>().ok())
            .is_some_and(|value| *value == *label)
    }) || Path::new(&path.to_string()).file_stem()?.to_str()? == label.to_string();
    exact.then_some(path)
}

pub(super) fn load(id: &str, size: u32) -> Option<Vec<u8>> {
    if size != SIDE as u32 || !valid_name(id) {
        return None;
    }
    autoreleasepool(|_| {
        let workspace = NSWorkspace::sharedWorkspace();
        let path = application(&workspace, id)?;
        // NSWorkspace may cache its image. Use a private copy and do not
        // change that image's size, draw in a window or lock AppKit focus.
        let icon = workspace.iconForFile(&path).copy();
        let mut bounds = CGRect::new(CGPoint::ZERO, CGSize::new(f64::from(size), f64::from(size)));
        // SAFETY: valid in-out rectangle. No window context or image hints.
        let image = unsafe { icon.CGImageForProposedRect_context_hints(&mut bounds, None, None) }?;
        raster(&image)
    })
}

fn raster(image: &CGImage) -> Option<Vec<u8>> {
    let w = CGImage::width(Some(image));
    let h = CGImage::height(Some(image));
    if w == 0 || h == 0 || w.max(h) > 4096 {
        return None;
    }
    // SAFETY: kCGColorSpaceSRGB is an immutable system constant.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
    let mut rgba = vec![0u8; SIDE * SIDE * 4];
    let format = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
    // SAFETY: the buffer has SIDE packed RGBA rows and stays exclusive to
    // the context until released. CGImage rows are already top-to-bottom.
    let ctx = unsafe {
        CGBitmapContextCreate(
            rgba.as_mut_ptr().cast(),
            SIDE,
            SIDE,
            8,
            SIDE * 4,
            Some(&space),
            format,
        )
    }?;
    let side = SIDE as f64;
    let scale = side / w.max(h) as f64;
    let (w, h) = (w as f64 * scale, h as f64 * scale);
    let rect = CGRect::new(
        CGPoint::new((side - w) / 2., (side - h) / 2.),
        CGSize::new(w, h),
    );
    CGContext::set_interpolation_quality(Some(&ctx), CGInterpolationQuality::High);
    CGContext::draw_image(Some(&ctx), rect, Some(image));
    drop(ctx);
    let mut visible = false;
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let a = u32::from(pixel[3]);
        if a == 0 {
            pixel[..3].fill(0);
            continue;
        }
        visible = true;
        if a < 255 {
            for value in &mut pixel[..3] {
                *value = ((u32::from(*value) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    visible.then_some(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_graphics::CGBitmapContextCreateImage;

    #[test]
    fn app_hints_are_not_paths_or_urls() {
        for value in [
            "",
            "..",
            "./test",
            "~user",
            "/Applications/A.app",
            r"C:\Apps\A.exe",
            "https://example.org/Icon.app",
            "file:///tmp",
            "A\0B",
            "Name\n",
            "App\u{202e}",
        ] {
            assert!(!valid_name(value));
            assert!(load(value, 64).is_none());
        }
        assert!(!valid_name(&"a".repeat(256)));
        assert_eq!(identifier("某个应用"), None);
        assert_eq!(
            identifier("com.example.Third-Party"),
            Some("com.example.Third-Party")
        );
        assert!(load("com.apple.Terminal", u32::MAX).is_none());
    }

    #[test]
    fn bitmap_rows_and_straight_alpha_are_preserved() {
        // CoreGraphics only, with known top and bottom rows in memory.
        let mut input = vec![0_u8; SIDE * SIDE * 4];
        for (index, pixel) in input.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *pixel = match (index / SIDE < SIDE / 2, index % SIDE < SIDE / 2) {
                (true, true) => [255, 0, 0, 255],
                (true, false) => [0, 128, 0, 128],
                (false, true) => [0, 0, 255, 255],
                (false, false) => [0, 0, 0, 0],
            };
        }
        // SAFETY: The immutable system color name and backing storage remain
        // valid until both the test image and its source context drop.
        let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).unwrap();
        let image_layout =
            CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
        let context = unsafe {
            CGBitmapContextCreate(
                input.as_mut_ptr().cast(),
                SIDE,
                SIDE,
                8,
                SIDE * 4,
                Some(&space),
                image_layout,
            )
        }
        .unwrap();
        let source = CGBitmapContextCreateImage(Some(&context)).unwrap();
        let pixels = raster(&source).unwrap();
        let at = |x: usize, y: usize| pixels.as_chunks::<4>().0[y * SIDE + x];
        assert_eq!(at(8, 8), [255, 0, 0, 255]);
        assert_eq!(at(48, 8), [0, 255, 0, 128]);
        assert_eq!(at(8, 48), [0, 0, 255, 255]);
        assert_eq!(at(48, 48), [0; 4]);
    }

    #[test]
    #[ignore = "reads only installed Apple Terminal, TextEdit and Finder icons on an isolated worker"]
    fn installed_system_icons_on_worker() {
        let task = std::thread::spawn(|| {
            assert!(objc2::MainThreadMarker::new().is_none());
            let mut previous = Vec::new();
            let mut rerenders = 0;
            for (id, localized) in [
                ("com.apple.Terminal", "终端"),
                ("com.apple.TextEdit", "文本编辑"),
                ("com.apple.finder", "访达"),
            ] {
                assert_eq!(identifier(localized), Some(id));
                // Check identity before artwork: AppKit can refresh a cached
                // rendition even when both requests resolve the same URL.
                autoreleasepool(|_| {
                    let workspace = NSWorkspace::sharedWorkspace();
                    let url = workspace
                        .URLForApplicationWithBundleIdentifier(&NSString::from_str(id))
                        .expect("missing system app");
                    let path = url.path().unwrap();
                    assert!(url.isFileURL() && path.hasPrefix(ns_string!("/System/")));
                    for key in [id, localized] {
                        assert!(application(&workspace, key).is_some_and(|p| p == path));
                    }
                    if id == "com.apple.Terminal" {
                        let label = ns_string!("Terminal");
                        let by_name =
                            registered_name(&workspace, label).expect("name lookup failed");
                        assert!(by_name == path);
                        assert!(named_app_path(label, &by_name).is_some_and(|p| p == path));
                        assert!(named_app_path(ns_string!("Unrelated"), &by_name).is_none());
                    }
                });
                let rgba = super::super::load_app_icon(id, 64).expect("missing system icon");
                let alias =
                    super::super::load_app_icon(localized, 64).expect("missing localized icon");
                rerenders += usize::from(rgba != alias);
                for bitmap in [&rgba, &alias] {
                    assert_eq!(bitmap.len(), 64 * 64 * 4);
                    let pixels = bitmap.as_chunks::<4>().0;
                    assert!(pixels.iter().any(|p| p[3] == 0));
                    assert!(pixels.iter().any(|p| p[3] == 255));
                    assert!(!previous.contains(bitmap), "identical generic icons");
                }
                previous.extend([rgba, alias]);
            }
            println!(
                "SYSTEM_ICONS worker=1 size=64 applications=3 aliases=3 distinct=3 rerenders={rerenders}"
            );
        });
        task.join().unwrap();
    }
}
