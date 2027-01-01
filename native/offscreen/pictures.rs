//! Synthetic, independent pictures and rich/plain alternatives. Neither
//! clipboard operations nor image rendering here touch desktop services.
use super::*;
use cliploom::picture::ImageKind;

const PLAIN: &str = "本周计划";
const HTML: &str = "<p><strong>本周计划</strong></p>";

fn rich() -> Payload {
    Payload {
        text: PLAIN.into(),
        html: Some(HTML.into()),
        image: None,
    }
}

// The orange disk and diagonal ridges make a crop, stretch, or swapped
// channel obvious in the rendered review frames. The sky has partial alpha.
pub(super) fn landscape(w: u32, h: u32) -> Payload {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let u = x * 1000 / w as i32;
            let v = y * 1000 / h as i32;
            let radius = (w.min(h) / 8) as i32;
            let dx = x - (w * 69 / 100) as i32;
            let dy = y - (h * 29 / 100) as i32;
            let ridge = 228 + (u - 320).abs() * 6 / 5;
            let color = if v > 727 + (u - 950).pow(2) / 1940 {
                [13, 75, 77, 255]
            } else if v > 624 + (u + 35).pow(2) / 1530 {
                [20, 114, 103, 255]
            } else if v > 720 {
                [126, 201, 193, 255]
            } else if v > 416 + (u - 857).abs() / 2 {
                [42, 145, 129, 255]
            } else if v > ridge {
                if v < 320 + (u - 320).abs() / 2 {
                    [248, 250, 241, 255]
                } else if u > 320 {
                    [80, 161, 147, 255]
                } else {
                    [123, 183, 154, 255]
                }
            } else if v > 398 + (u - 545).abs() {
                [163, 202, 171, 255]
            } else if dx * dx + dy * dy < radius * radius {
                [248, 142, 56, 255]
            } else {
                [117 + (v / 6) as u8, 195 + (v / 24) as u8, 216, 202]
            };
            rgba.extend_from_slice(&color);
        }
    }
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&rgba).unwrap();
        writer.finish().unwrap();
    }
    Payload::picture(ImageKind::Png, bytes).unwrap()
}

fn started(w: f32, h: f32, library: bool, images: bool) -> Fixture {
    let mut f = if library {
        Fixture::new_library(w, h)
    } else {
        Fixture::new(w, h)
    };
    f.click(if library {
        "在本机保留历史"
    } else {
        "开启本次记录"
    });
    f.wait(|s| s.primed() && !s.is_saving());
    if images {
        f.shell.session.as_mut().unwrap().set_images(true);
        f.wait(|s| s.primed() && !s.is_saving());
    }
    f.shell.session.as_mut().unwrap().set_send(true);
    f.wait(|s| s.primed() && !s.is_saving());
    f.toggle();
    assert!(!f.state().visible);
    f
}

fn offer(f: &mut Fixture, data: Payload) {
    let count = f.state().count();
    let mut state = f.board.0.lock().unwrap();
    state.generation += 1;
    state.unversioned_empty = false;
    state.own = false;
    state.data = data;
    drop(state);
    (f.signal)(NativeEvent::Changed);
    f.wait(|s| s.count() == count + 1 && !s.is_saving());
}

fn picture(f: &mut Fixture, width: u32, height: u32) {
    let stop = Instant::now() + Duration::from_secs(5);
    let label = format!("静态图片 · PNG · {width} × {height} 像素");
    loop {
        f.frame();
        if let Some(rect) = f.ctx.accessibility().nodes.into_iter().find_map(|(_, n)| {
            (n.role() == Role::Image && n.label() == Some(&label)).then(|| n.bounds().unwrap())
        }) {
            let pixels = f.surface.snapshot();
            assert!(
                rect.x0 >= 0.
                    && rect.y0 >= 0.
                    && rect.x1 <= pixels.width as f64
                    && rect.y1 <= pixels.height as f64
            );
            let expected = width as f64 / height as f64;
            assert!(
                (rect.width() - rect.height() * expected).abs() <= 1.5,
                "stretched picture"
            );
            assert!(
                pixels
                    .pixels
                    .iter()
                    .any(|pixel| pixel & 0x00ff_ffff == 0x00f8_8e38),
                "missing disk"
            );
            return;
        }
        assert!(
            Instant::now() < stop,
            "no picture on {:?}",
            f.state().screen
        );
        thread::park_timeout(Duration::from_millis(10));
    }
}

fn no_text_actions(f: &Fixture) {
    for label in [
        "动作",
        "编辑副本",
        "套用模板",
        "存为规则",
        "复制纯文本",
        "以纯文本粘贴到",
        "预览粘贴规则",
        "JSON 排版",
    ] {
        assert!(!f.exposed(label), "unexpected control {label}");
    }
}

#[test]
fn a_picture_is_an_explicit_copy_only_and_keeps_its_actual_encoded_bytes() {
    for (w, h) in [(1000., 460.), (768., 324.), (360., 300.)] {
        let mut f = started(w, h, false, true);
        let data = landscape(640, 360);
        offer(&mut f, data.clone());
        f.toggle();
        picture(&mut f, 640, 360);
        assert!(f.state().picture_selected());
        no_text_actions(&f);
        f.key(InputKey::Enter);
        f.ctx.input.push_shortcut(Shortcut::command('k'));
        f.frame();
        assert_eq!(f.state().screen, Screen::Cards);
        assert_eq!(f.state().stats(), (1, 0, 0));
        let old = f.button("复制图片");
        f.key(InputKey::Space);
        assert_eq!(f.state().screen, Screen::Preview);
        picture(&mut f, 640, 360);
        assert!(!f.action(old, Action::Click));
        no_text_actions(&f);
        let id = f.state().selected.entry().unwrap();
        let rendered =
            Arc::downgrade(&f.shell.session.as_mut().unwrap().picture(id, true).unwrap());
        let copy = f.button("复制图片");
        assert!(f.action(copy, Action::Focus));
        f.frame();
        f.key(InputKey::Enter);
        assert!(!f.state().busy() && f.state().stats() == (1, 0, 0));
        f.board.0.lock().unwrap().expected_representation = Some(data.clone());
        f.click("复制图片");
        f.wait(|s| !s.visible && !s.busy());
        assert!(f.board.0.lock().unwrap().data == data);
        assert_eq!((f.state().verified_writes(), f.state().sent_count), (1, 0));
        assert!(!f.exposed("静态图片") && !f.action(copy, Action::Click));
        assert!(rendered.upgrade().is_none());
    }
}

#[test]
fn pictures_can_be_starred_and_deleted_without_reusing_a_previous_copy_or_thumbnail() {
    let mut f = started(768., 324., true, true);
    offer(&mut f, Payload::plain("other"));
    offer(&mut f, landscape(180, 360));
    f.toggle();
    picture(&mut f, 180, 360);
    f.click("收藏第 1 条");
    f.wait(|s| !s.is_saving() && s.saved_count() == 1);
    let old = f.button("复制图片");
    f.click("设置分组");
    assert!(f.exposed("180 × 360 像素") && !f.exposed("空白文字"));
    assert!(!f.exposed("静态图片"));
    f.click("删除此条");
    assert!(f.exposed("180 × 360 像素"));
    f.click("确认删除");
    f.wait(|s| !s.is_saving() && s.count() == 1);
    assert!(!f.exposed("180 × 360") && !f.action(old, Action::Click));
    f.key(InputKey::Right);
    f.button("复制纯文本");
    assert!(!f.exposed("复制图片") && f.state().stats() == (2, 0, 0));
}

#[test]
fn format_selection_retires_prior_confirmation_and_never_turns_return_into_paste() {
    for (w, h) in [(1000., 460.), (768., 324.), (360., 300.)] {
        let mut f = started(w, h, false, false);
        let data = rich();
        offer(&mut f, data.clone());
        f.toggle();
        f.key(InputKey::Space);
        assert!(!f.state().rich_output() && !f.exposed(HTML));
        let before = f.state().selected.ready().unwrap();
        let old_plain = f.button("复制纯文本");
        f.click("保留格式");
        assert!(f.state().rich_output() && f.exposed(HTML) && f.exposed(PLAIN));
        assert_ne!(f.state().selected.ready(), Some(before));
        assert!(!f.action(old_plain, Action::Click));
        no_text_actions(&f);
        f.ctx.input.push_shortcut(Shortcut::command('k'));
        f.frame();
        let old_rich = f.button("复制富文本");
        assert!(f.action(old_rich, Action::Focus));
        f.frame();
        f.key(InputKey::Enter);
        assert!(!f.state().busy() && f.state().stats() == (1, 0, 0));
        f.click("纯文本");
        assert!(!f.state().rich_output() && !f.exposed(HTML));
        assert!(!f.action(old_rich, Action::Click));
        f.click("保留格式");
        f.board.0.lock().unwrap().expected_representation = Some(data.clone());
        f.click("复制富文本");
        f.wait(|s| !s.busy() && !s.visible);
        assert!(f.board.0.lock().unwrap().data == data);
        assert_eq!((f.state().verified_writes(), f.state().sent_count), (1, 0));
        f.toggle();
        f.key(InputKey::Space);
        assert!(!f.state().rich_output() && !f.exposed(HTML));
        f.click("复制纯文本");
        f.wait(|s| !s.visible && !s.busy());
        assert!(f.board.0.lock().unwrap().data == Payload::plain(PLAIN));
        assert_eq!(f.state().verified_writes(), 2);
    }
}

#[test]
fn changing_the_format_during_a_press_retires_the_old_copy_release() {
    let mut f = started(768., 324., false, false);
    offer(&mut f, rich());
    f.toggle();
    f.key(InputKey::Space);
    let earlier = f.state().selected.ready().unwrap();
    f.press(f.button("复制纯文本"));
    assert!(f.action(f.button("保留格式"), Action::Click));
    // CPUI routes a pointer release before queued AX clicks. Commit the
    // switch while the press is held, then deliver the old release.
    f.frame();
    assert!(f.state().rich_output());
    f.release();
    assert!(f.state().rich_output() && !f.state().busy());
    assert!(
        f.shell
            .session
            .as_mut()
            .unwrap()
            .submit(cliploom::engine::Intent::Copy, earlier)
            .is_err()
    );
    assert_eq!(f.state().stats(), (1, 0, 0));
    assert!(f.state().target_name().is_none());
}

#[test]
fn a_new_copy_cannot_be_replaced_from_an_older_image_or_formatted_text_preview() {
    for images in [false, true] {
        let mut f = started(768., 324., false, images);
        offer(&mut f, if images { landscape(640, 360) } else { rich() });
        f.toggle();
        f.key(InputKey::Space);
        if images {
            picture(&mut f, 640, 360);
        } else {
            f.click("保留格式");
        }
        let old = f.button(if images {
            "复制图片"
        } else {
            "复制富文本"
        });
        offer(&mut f, Payload::plain("newer"));
        f.press(old);
        f.release();
        f.wait(|s| !s.busy());
        assert!(!f.state().can_replace() && !f.exposed("仅复制旧结果…"));
        assert_eq!(f.state().stats(), (2, 0, 0));
        assert!(f.board.0.lock().unwrap().data == Payload::plain("newer"));
        assert_eq!(f.state().sent_count, 0);
    }
}

#[test]
fn empty_clipboard_requires_its_dedicated_button_and_a_fresh_selection() {
    for images in [false, true] {
        for changed in [false, true] {
            let mut f = started(360., 300., true, images);
            let data = if images { landscape(320, 180) } else { rich() };
            offer(&mut f, data.clone());
            f.shell
                .session
                .as_mut()
                .unwrap()
                .set_recording(Recording::Paused);
            f.wait(|s| !s.is_saving() && s.recording == Recording::Paused);
            {
                let mut board = f.board.0.lock().unwrap();
                board.unversioned_empty = true;
                board.data = Payload::plain("");
            }
            f.toggle();
            f.wait(Session::may_fill_empty);
            assert!(f.state().selected.ready().is_none());
            f.key(InputKey::Right);
            f.wait(|s| s.selected_row().is_some());
            f.key(InputKey::Space);
            let label = if images {
                picture(&mut f, 320, 180);
                "替换剪贴板并复制图片"
            } else {
                f.click("保留格式");
                "替换剪贴板并复制富文本"
            };
            let button = f.button(label);
            assert!(f.exposed("仍为空时复制"));
            f.key(InputKey::Enter);
            assert!(!f.state().busy() && f.state().stats() == (1, 0, 0));
            {
                let mut board = f.board.0.lock().unwrap();
                if changed {
                    board.data = Payload::plain("outside");
                    board.unversioned_empty = false;
                    board.generation += 1;
                } else {
                    board.expected_representation = Some(data.clone());
                }
            }
            f.press(button);
            f.release();
            f.wait(|s| !s.busy());
            assert!(!f.state().may_fill_empty() && !f.state().can_replace());
            assert_eq!(f.state().sent_count, 0);
            if changed {
                assert!(f.board.0.lock().unwrap().data == Payload::plain("outside"));
                assert_eq!(f.state().verified_writes(), 0);
                assert!(!f.exposed("仅复制旧结果…"));
            } else {
                assert!(f.board.0.lock().unwrap().data == data);
                assert_eq!(f.state().verified_writes(), 1);
            }
        }
    }
}

#[test]
fn external_markup_is_not_displayed_or_copied() {
    let mut f = started(768., 324., false, false);
    let mut data = rich();
    data.html =
        Some("<img src='https://example.invalid/blocked'><script>unexpected()</script>".into());
    offer(&mut f, data);
    f.toggle();
    f.key(InputKey::Space);
    assert!(!f.state().can_keep_format());
    assert!(!f.exposed("example.invalid") && !f.exposed("unexpected()"));
    assert!(!f.exposed("复制富文本"));
    f.click("复制纯文本");
    f.wait(|s| !s.visible && !s.busy());
    assert!(f.board.0.lock().unwrap().data == Payload::plain(PLAIN));
}

#[test]
#[ignore = "renders safe, synthetic PNG and HTML previews to CLIPLOOM_PICTURE_REVIEW"]
fn export_picture_ui() {
    use super::review::save;
    let dir = std::path::PathBuf::from(
        std::env::var_os("CLIPLOOM_PICTURE_REVIEW").expect("set a new directory"),
    );
    std::fs::create_dir(&dir).unwrap();
    for (name, w, h) in [
        ("wide", 1000., 460.),
        ("compact", 768., 324.),
        ("narrow", 360., 360.),
    ] {
        let save_page = |f: &mut Fixture, page: &str| save(f, &dir, &format!("{name}-{page}"));
        let mut f = started(w, h, true, true);
        offer(&mut f, Payload::plain("行程安排\n周五下午出发，周日返程。"));
        offer(&mut f, rich());
        offer(&mut f, landscape(640, 360));
        f.toggle();
        picture(&mut f, 640, 360);
        save_page(&mut f, "cards");
        f.key(InputKey::Space);
        picture(&mut f, 640, 360);
        save_page(&mut f, "image");
        f.key(InputKey::Escape);
        f.key(InputKey::Right);
        f.key(InputKey::Space);
        save_page(&mut f, "text");
        f.click("保留格式");
        save_page(&mut f, "html");
        assert_eq!(f.state().stats(), (3, 0, 0));
    }
}
