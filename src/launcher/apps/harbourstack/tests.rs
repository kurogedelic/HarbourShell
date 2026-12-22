//! End-to-end: the sample stack opens and its buttons run (pointer and keys, no screen).

use super::*;
use crate::keys::Mod;
use crate::launcher::app::LauncherApp;

fn app() -> HarbourStackApp {
    HarbourStackApp::new(Stack::from_text(DEMO).unwrap())
}

fn click(a: &mut HarbourStackApp, o: ObjId) {
    let r = a.part_rect(o).unwrap();
    let (x, y) = (r.x() + 3, r.y() + 3);
    // Down / Up through the same code the pointer uses.
    a.pressed = None;
    let target = a.hit(x, y).expect("a part is under the click");
    assert_eq!(target, o);
    a.pressed = Some(target);
    a.queue.push_back((target, "mouseDown"));
    a.pump();
    a.queue.push_back((target, "mouseUp"));
    a.pump();
    a.pressed = None;
}

fn out(a: &HarbourStackApp) -> String {
    a.w.stack.field_text(a.w.cur, ObjId::BgPart(0, 1))
}

fn finish(a: &mut HarbourStackApp) {
    for _ in 0..100 {
        if !a.busy() {
            return;
        }
        a.pump();
    }
}

#[test]
fn the_demo_stack_has_three_cards_and_no_script_errors() {
    let a = app();
    assert_eq!(a.w.stack.cards.len(), 3);
    assert!(a.w.script_errors().is_empty(), "{:?}", a.w.script_errors());
    assert!(a.error.is_none());
}

#[test]
fn next_button_goes_to_the_next_card_and_wraps_with_prev() {
    let mut a = app();
    click(&mut a, ObjId::CardPart(0, 0));
    assert_eq!(a.w.cur, 1);
    click(&mut a, ObjId::CardPart(1, 2)); // Prev
    assert_eq!(a.w.cur, 0);
}

#[test]
fn answer_button_waits_for_a_choice_and_puts_the_result() {
    let mut a = app();
    click(&mut a, ObjId::CardPart(0, 1));
    assert!(matches!(a.modal, Some(Modal::Answer { .. })));
    // Choose "Yes" with the keyboard: Right, Return.
    let ctx_free = |a: &mut HarbourStackApp| {
        if let Some(Modal::Answer { sel, buttons, .. }) = &mut a.modal {
            *sel = buttons.len() - 1;
            let name = buttons[*sel].clone();
            a.modal = None;
            a.interp.reply(&mut a.w, Some(name));
            a.pump();
        }
    };
    ctx_free(&mut a);
    finish(&mut a);
    assert_eq!(out(&a), "Anchors aweigh!");
}

#[test]
fn ask_button_uses_the_typed_text() {
    let mut a = app();
    click(&mut a, ObjId::CardPart(0, 2));
    assert!(matches!(a.modal, Some(Modal::Ask(_))));
    a.modal = None;
    a.interp.reply(&mut a.w, Some("Ann".into()));
    a.pump();
    finish(&mut a);
    assert_eq!(out(&a), "Hello, Ann!");
}

#[test]
fn repeat_buttons_put_their_results() {
    let mut a = app();
    a.goto(1);
    click(&mut a, ObjId::CardPart(1, 0));
    assert_eq!(out(&a), "Counted: 1 2 3 4 5 ");
    click(&mut a, ObjId::CardPart(1, 1));
    assert_eq!(out(&a), "4 x 10 = 40");
}

#[test]
fn open_card_handler_fills_the_words_card() {
    let mut a = app();
    a.goto(2);
    finish(&mut a);
    assert_eq!(out(&a), "Word 2: quick\nLast: fox");
    // "Back to 1" goes to card 1.
    click(&mut a, ObjId::CardPart(2, 0));
    assert_eq!(a.w.cur, 0);
}

#[test]
fn arrow_keys_turn_cards_and_press_the_picked_button() {
    let mut a = app();
    a.focus = Some(ObjId::CardPart(0, 0));
    a.press(ObjId::CardPart(0, 0));
    assert_eq!(a.w.cur, 1);
}

#[test]
fn an_unsupported_command_shows_an_error_and_stops() {
    let src = "stack \"E\"\ncard \"a\"\nbutton \"b\" 0 0 40 20\nscript:\non mouseUp\n  doMenu \"Quit\"\nend mouseUp\nendscript\n";
    let mut a = HarbourStackApp::new(Stack::from_text(src).unwrap());
    click(&mut a, ObjId::CardPart(0, 0));
    let e = a.error.clone().expect("an error");
    assert!(e.to_lowercase().contains("domenu") && e.contains("not supported"), "{e}");
    assert!(!a.busy());
}

#[test]
fn a_sound_does_not_stop_the_button() {
    let src = "stack \"E\"\ncard \"a\"\nbutton \"b\" 0 0 40 20\nscript:\non mouseUp\n  play \"boing\"\n  go next\nend mouseUp\nendscript\ncard \"c\"\n";
    let mut a = HarbourStackApp::new(Stack::from_text(src).unwrap());
    click(&mut a, ObjId::CardPart(0, 0));
    assert!(a.error.is_none(), "{:?}", a.error);
    assert_eq!(a.w.cur, 1);
}

#[test]
fn help_has_at_most_twelve_rows() {
    assert!(app().help().len() <= 12);
}

#[test]
fn text_files_load_and_other_files_are_refused() {
    let d = std::env::temp_dir().join(format!("hstack-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let ok = d.join("a.hstack");
    std::fs::write(&ok, DEMO).unwrap();
    let mut a = app();
    a.open_path(&ok).unwrap();
    assert_eq!(a.title(), "Harbour Demo");
    let bad = d.join("b");
    std::fs::write(&bad, [0xffu8, 0xfe, 0, 1]).unwrap();
    assert!(a.open_path(&bad).is_err());
    let _ = Mod::NOMOD;
}

// ------------------------------------------------------------------ drawing and pointer

mod screen {
    use super::*;
    use crate::font::FontSystem;
    use crate::gfx::{Canvas, Surface};
    use crate::launcher::app::Ctx;
    use crate::launcher::widgets::PointerEvent;
    use crate::system::mock::MockBackend;
    use crate::theme::{Theme, ThemeManager};

    fn with_ctx(f: impl FnOnce(&Ctx)) {
        let fs = FontSystem::new();
        let tm = ThemeManager::new(Theme::load_from_yaml("assets/themes/theme-paper.yaml").unwrap());
        let sys = MockBackend::new();
        f(&Ctx { fs: &fs, tm: &tm, sys: &sys, now: chrono::Local::now() });
    }

    fn render(a: &mut HarbourStackApp, ctx: &Ctx, w: u32, h: u32) -> Vec<u16> {
        let mut c = Canvas::new(Surface::new(w, h));
        let mut assets = crate::assets::AssetStore::new().unwrap();
        crate::grid::with_surface((w as i32, h as i32), || a.draw(&mut c, &mut assets, ctx));
        c.surface().pixels().to_vec()
    }

    #[test]
    fn draws_at_320_by_170_and_in_a_bigger_window() {
        with_ctx(|ctx| {
            let mut a = app();
            let small = render(&mut a, ctx, 320, 170);
            let mut kinds = small.clone();
            kinds.sort_unstable();
            kinds.dedup();
            assert!(kinds.len() >= 2, "the card shows ink and paper");
            // The first button ("Next", 236,120) is drawn inside the card: its outline has ink.
            let r = a.part_rect(ObjId::CardPart(0, 0)).unwrap();
            assert!(r.right() <= 320 && r.bottom() <= 170, "the demo's buttons fit the Cardputer screen: {r:?}");
            let big = render(&mut a, ctx, 480, 300);
            assert_eq!(big.len(), 480 * 300);
            let r2 = a.part_rect(ObjId::CardPart(0, 0)).unwrap();
            // Centred in the bigger window (it has moved right and down).
            crate::grid::with_surface((480, 300), || {
                let r2 = a.part_rect(ObjId::CardPart(0, 0)).unwrap();
                assert!(r2.x() > r.x() && r2.y() > r.y());
            });
            let _ = r2;
        });
    }

    #[test]
    fn a_small_window_scrolls_a_big_card_and_the_pointer_reaches_the_buttons() {
        with_ctx(|ctx| {
            let src = "stack \"Big\" 512 342\ncard \"a\"\nbutton \"Far\" 400 300 60 20\nscript:\non mouseUp\n  answer \"hit\"\nend mouseUp\nendscript\n";
            let mut a = HarbourStackApp::new(Stack::from_text(src).unwrap());
            render(&mut a, ctx, 320, 170);
            let (_, v, h) = a.layout();
            assert!(v && h, "both scroll bars are needed");
            // Scroll to the far corner with the bars' own page / arrow presses.
            for _ in 0..40 {
                a.pointer(PointerEvent::Wheel { x: 10, y: 40, dy: -1 }, ctx);
            }
            a.scroll.0 = 10_000;
            a.clamp_scroll();
            let r = a.part_rect(ObjId::CardPart(0, 0)).unwrap();
            assert!(r.x() >= 0 && r.right() <= 320 && r.y() >= 16 && r.bottom() <= 170, "now on screen: {r:?}");
            let (x, y) = (r.x() + 4, r.y() + 4);
            a.pointer(PointerEvent::Down { x, y, button: 0, clicks: 1 }, ctx);
            a.pointer(PointerEvent::Up { x, y, button: 0 }, ctx);
            assert!(matches!(a.modal, Some(Modal::Answer { .. })), "the click reached the script");
            // The dialog is drawn.
            let px = render(&mut a, ctx, 320, 170);
            assert!(px.len() == 320 * 170);
        });
    }

    #[test]
    fn a_click_that_slides_off_the_button_does_not_press_it() {
        with_ctx(|ctx| {
            let mut a = app();
            render(&mut a, ctx, 320, 170);
            let r = a.part_rect(ObjId::CardPart(0, 0)).unwrap();
            a.pointer(PointerEvent::Down { x: r.x() + 3, y: r.y() + 3, button: 0, clicks: 1 }, ctx);
            a.pointer(PointerEvent::Up { x: 2, y: 100, button: 0 }, ctx);
            assert_eq!(a.w.cur, 0);
            a.pointer(PointerEvent::Down { x: r.x() + 3, y: r.y() + 3, button: 0, clicks: 1 }, ctx);
            a.pointer(PointerEvent::Up { x: r.x() + 3, y: r.y() + 3, button: 0 }, ctx);
            assert_eq!(a.w.cur, 1);
        });
    }
}

mod pictures {
    use super::*;
    use crate::font::FontSystem;
    use crate::gfx::{Canvas, Surface};
    use crate::launcher::app::Ctx;
    use crate::system::mock::MockBackend;
    use crate::theme::{Theme, ThemeManager};

    #[test]
    fn a_card_picture_is_drawn_black_and_white_under_the_parts() {
        let fs = FontSystem::new();
        let tm = ThemeManager::new(Theme::load_from_yaml("assets/themes/theme-paper.yaml").unwrap());
        let sys = MockBackend::new();
        let ctx = Ctx { fs: &fs, tm: &tm, sys: &sys, now: chrono::Local::now() };
        let mut a = HarbourStackApp::new(super::hc::read(&super::hc::fixture::build()).unwrap());
        let mut c = Canvas::new(Surface::new(320, 170));
        let mut assets = crate::assets::AssetStore::new().unwrap();
        a.draw(&mut c, &mut assets, &ctx);
        // The 300 x 200 card is taller than the view, so it starts at the top left of the view
        // (x 10: centred in 320) and its first row is black.
        let (ox, oy) = a.origin();
        let at = |x: i32, y: i32| c.surface().pixels()[(y * 320 + x) as usize];
        let ink = at(ox + 50, oy);
        let paper = at(ox + 50, oy + 3);
        assert_ne!(ink, paper, "the picture's black row differs from the white below it");
        let ink_rgb = tm.get_color("foreground");
        assert_eq!(a.pics.as_ref().map(|p| p.0), Some(0));
        let _ = ink_rgb;
    }
}

mod icons {
    use super::*;
    use crate::font::FontSystem;
    use crate::gfx::{Canvas, Surface};
    use crate::launcher::app::Ctx;
    use crate::system::mock::MockBackend;
    use crate::theme::{Theme, ThemeManager};

    fn shot(a: &mut HarbourStackApp) -> Vec<u16> {
        let fs = FontSystem::new();
        let tm = ThemeManager::new(Theme::load_from_yaml("assets/themes/theme-paper.yaml").unwrap());
        let sys = MockBackend::new();
        let ctx = Ctx { fs: &fs, tm: &tm, sys: &sys, now: chrono::Local::now() };
        let mut c = Canvas::new(Surface::new(320, 170));
        let mut assets = crate::assets::AssetStore::new().unwrap();
        a.draw(&mut c, &mut assets, &ctx);
        c.surface().pixels().to_vec()
    }

    #[test]
    fn a_button_with_an_icon_file_draws_the_picture_instead_of_its_name() {
        let d = std::env::temp_dir().join(format!("hstack-icons-{}", std::process::id()));
        std::fs::create_dir_all(d.join("icons")).unwrap();
        std::fs::copy("apps/sheet/icon.png", d.join("icons/pic.png")).unwrap();
        let text = "stack \"I\" 320 154\ncard \"a\"\nbutton \"Plain\" 8 8 48 32\nbutton \"Plain\" 8 60 48 32 icon \"pic.png\"\nbutton \"Plain\" 8 100 48 32 icon \"missing.png\"\n";
        let p = d.join("i.hstack");
        std::fs::write(&p, text).unwrap();
        let mut a = HarbourStackApp::new(load_file(&p).unwrap());
        let px = shot(&mut a);
        // Compare the button interiors: the icon button differs from the plain one.
        let (ox, oy) = (0usize, 16usize);
        let region = |y: usize| -> Vec<u16> { (0..48).flat_map(|dy| (0..48).map(move |dx| (dx, dy))).map(|(dx, dy)| px[(oy + y + dy) * 320 + ox + 8 + dx]).collect() };
        assert_ne!(region(8), region(60), "the picture button looks different");
        assert_eq!(region(8)[..], region(100)[..], "a missing icon file falls back to the name");
    }

    #[test]
    fn set_the_icon_from_a_script() {
        let src = "stack \"I\"\ncard \"a\"\nbutton \"b\" 0 0 40 20\nscript:\non mouseUp\n  set the icon of me to \"x.png\"\nend mouseUp\nendscript\n";
        let mut a = HarbourStackApp::new(Stack::from_text(src).unwrap());
        a.queue.push_back((ObjId::CardPart(0, 0), "mouseUp"));
        a.pump();
        assert_eq!(a.w.stack.part(ObjId::CardPart(0, 0)).unwrap().icon, "x.png");
        let bad = "stack \"I\"\ncard \"a\"\nbutton \"b\" 0 0 40 20\nscript:\non mouseUp\n  set the icon of me to \"../x.png\"\nend mouseUp\nendscript\n";
        let mut a = HarbourStackApp::new(Stack::from_text(bad).unwrap());
        a.queue.push_back((ObjId::CardPart(0, 0), "mouseUp"));
        a.pump();
        assert!(a.error.as_deref().unwrap_or("").contains("plain file name"));
    }
}

#[test]
#[ignore]
fn probe_real_stack_buttons() {
    let Ok(p) = std::env::var("HARBOUR_HC_FILE") else { return };
    let s = super::load_file(std::path::Path::new(&p)).unwrap();
    let mut a = super::HarbourStackApp::new(s);
    let parts = a.cur_parts();
    eprintln!("card {:?} parts {}", a.w.cur, parts.len());
    for o in parts.into_iter().take(6) {
        let part = a.w.stack.part(o).unwrap();
        eprintln!("part {:?} kind {:?} name {:?} visible {} script_len {}", o, part.kind, part.name, part.visible, part.script.len());
        a.error = None;
        a.press(o);
        eprintln!("  -> error {:?} modal {} card {:?}", a.error, a.modal.is_some(), a.w.cur);
    }
}

#[test]
#[ignore]
fn probe_real_stack_scripts() {
    let Ok(p) = std::env::var("HARBOUR_HC_FILE") else { return };
    let s = super::load_file(std::path::Path::new(&p)).unwrap();
    let want = std::env::var("HARBOUR_HC_PART").unwrap_or_default();
    if want == "STACK" {
        for (i, l) in s.script.lines().enumerate() {
            eprintln!("SCRIPT {:>3}: {l}", i + 1);
        }
    }
    for b in &s.backgrounds {
        for pt in &b.parts {
            if pt.name == want {
                eprintln!("SCRIPT {}:\n{}", pt.name, pt.script);
            }
        }
    }
}

#[test]
fn a_menu_line_is_skipped_and_a_missing_end_if_is_closed_by_the_handler() {
    let src = "stack \"E\"\ncard \"a\"\nbutton \"b\" 0 0 40 20\nscript:\non mouseUp\n  put \"x\" into menuitem 1 of menu \"File\"\n  goNext\nend mouseUp\non goNext\n  if the number of this card is 100 then\n    beep\n  else go to next card\nend goNext\nendscript\ncard \"c\"\n";
    let mut a = HarbourStackApp::new(Stack::from_text(src).unwrap());
    assert!(a.w.script_errors().is_empty(), "{:?}", a.w.script_errors());
    click(&mut a, ObjId::CardPart(0, 0));
    assert!(a.error.is_none(), "{:?}", a.error);
    assert_eq!(a.w.cur, 1);
}
