//! The desk end to end (docs/DESIGN.md "Desk"): a bigger screen shows windows. The launcher runs
//! headless on the mock backend with a script; `expect:` steps check the focused screen and the
//! number of windows. Script clicks give desk coordinates.

use std::path::PathBuf;
use std::process::Command;

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("harbour-desk-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    for sub in ["data", "agent", "shots", "ime"] {
        std::fs::create_dir_all(d.join(sub)).unwrap();
    }
    std::fs::write(d.join("config.json"), "{}").unwrap();
    d
}

/// Run one script on a desk of `size`; returns the shots directory's files (name, bytes).
fn run(name: &str, size: &str, script: &str) -> Vec<(String, Vec<u8>)> {
    run_with(name, size, script, None)
}

/// [`run`] with Home folders (`folders.json` text).
fn run_with(name: &str, size: &str, script: &str, folders: Option<&str>) -> Vec<(String, Vec<u8>)> {
    run_seeded(name, size, script, folders, &|_| {})
}

/// [`run_with`] after `seed` has filled the scratch folder (its `desktop/` is the desk folder).
fn run_seeded(name: &str, size: &str, script: &str, folders: Option<&str>, seed: &dyn Fn(&std::path::Path)) -> Vec<(String, Vec<u8>)> {
    run_checked(name, size, script, folders, seed, &|_| {})
}

/// [`run_seeded`] that also lets `check` look at the scratch folder when the script is done.
fn run_checked(name: &str, size: &str, script: &str, folders: Option<&str>, seed: &dyn Fn(&std::path::Path), check: &dyn Fn(&std::path::Path)) -> Vec<(String, Vec<u8>)> {
    let d = scratch(name);
    if let Some(f) = folders {
        std::fs::write(d.join("folders.json"), f).unwrap();
    }
    seed(&d);
    let out = Command::new(env!("CARGO_BIN_EXE_harbour-shell"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env_remove("HARBOUR_ROOT")
        .env_remove("HARBOUR_SCRIPT_FILE")
        .env("HARBOUR_SCREEN", size)
        .env("HARBOUR_HEADLESS", "1")
        .env("HARBOUR_MOCK", "1")
        .env("HARBOUR_NO_EVDEV", "1")
        .env("HARBOUR_CONFIG", d.join("config.json"))
        .env("HARBOUR_DATA", d.join("data"))
        .env("HARBOUR_DESKTOP", d.join("desktop"))
        .env("HARBOUR_AGENT_DIR", d.join("agent"))
        .env("HARBOUR_IME_DIR", d.join("ime"))
        .env("HARBOUR_SHOT_DIR", d.join("shots"))
        .env("HARBOUR_SCRIPT", script)
        .env("HARBOUR_ORDER_FILE", d.join("order.txt"))
        .output()
        .expect("run harbour-shell");
    let err = String::from_utf8_lossy(&out.stderr);
    let report: Vec<&str> = err.lines().filter(|l| l.starts_with("script:") || l.starts_with("state:")).collect();
    if out.status.success() {
        check(&d);
    }
    let shots = std::fs::read_dir(d.join("shots"))
        .map(|it| it.flatten().map(|e| (e.file_name().to_string_lossy().to_string(), std::fs::read(e.path()).unwrap_or_default())).collect())
        .unwrap_or_default();
    let _ = std::fs::remove_dir_all(&d);
    assert!(out.status.success(), "{name}: exit {:?}\n{}", out.status.code(), report.join("\n"));
    assert!(!report.iter().any(|l| l.contains("unknown key") || l.contains("no tile")), "{name}: bad script\n{}", report.join("\n"));
    shots
}

#[test]
fn apps_open_in_windows_and_going_home_closes_them() {
    // Home is the desk itself (no window); (300, 440) is empty desk.
    run(
        "open-close",
        "800x480",
        "wait:200,expect:screen=home&windows=0,\
         goto:files,Return,wait:900,expect:screen=files&windows=1,\
         click:300:440,wait:100,expect:screen=home&windows=1,\
         goto:calculator,Return,wait:900,expect:screen=calculator&windows=2,\
         ctrl+`,wait:100,expect:screen=files,\
         hold:Escape:1100,wait:900,expect:screen=calculator&windows=1",
    );
}

#[test]
fn the_close_box_and_a_click_on_a_window_behind() {
    // Files opens at (8, 24), Calendar cascades to (24, 40): (12, 100) is Files only. Once Files is
    // in front its close box is at (13..23, 27..37).
    run(
        "close-focus",
        "800x480",
        "wait:200,goto:files,Return,wait:900,click:300:440,goto:calendar,Return,wait:900,expect:screen=calendar&windows=2,\
         click:12:100,wait:100,expect:screen=files,\
         click:300:440,wait:100,expect:screen=home,\
         click:17:31,wait:900,expect:windows=1&screen=calendar",
    );
}

#[test]
fn help_opens_in_a_window_of_its_own_and_esc_closes_it() {
    // Harbour menu (app menu, Left) > Help: the fourth entry while an app is in front.
    run(
        "help",
        "800x480",
        "wait:200,goto:calendar,Return,wait:900,menu,Left,Down,Down,Down,Return,wait:900,expect:windows=2&screen=helpcalendar,\
         Escape,wait:900,expect:windows=1&screen=calendar",
    );
}

#[test]
fn the_shot_is_the_whole_desk() {
    let shots = run("size", "640x360", "wait:200,shot:desk");
    let (_, bmp) = shots.iter().find(|(n, _)| n == "desk.bmp").expect("desk.bmp");
    let w = i32::from_le_bytes(bmp[18..22].try_into().unwrap());
    let h = i32::from_le_bytes(bmp[22..26].try_into().unwrap()).abs();
    assert_eq!((w, h), (640, 360));
}

#[test]
fn the_cardputer_size_has_no_desk() {
    run("no-desk", "320x170", "wait:200,expect:windows=0,goto:files,Return,wait:900,expect:screen=files&windows=0");
}

#[test]
fn a_folder_opens_in_a_window_and_its_apps_in_windows_of_their_own() {
    let folders = r#"{"version":1,"folders":[{"name":"Tools","items":["calculator","paint"]}]}"#;
    run_with(
        "folder",
        "800x480",
        "wait:200,expect:screen=home&windows=0,\
         goto:Tools,Return,wait:900,expect:screen=tools&windows=1,\
         Return,wait:900,expect:screen=calculator&windows=2,\
         hold:Escape:1100,wait:900,expect:screen=tools&windows=1,\
         Escape,wait:900,expect:screen=home&windows=0",
        Some(folders),
    );
    // On the Cardputer's own screen a folder is still a page of Home.
    run_with("folder-small", "320x170", "wait:200,goto:Tools,Return,wait:900,expect:screen=home", Some(folders));
}

#[test]
fn a_window_behind_closes_from_its_own_close_box() {
    // Files opens at the top-left of the free area and Calendar cascades over it: Files' close box
    // (drawn on every window) stays in view at (16, 33) and closes Files without touching Calendar.
    run(
        "back-close",
        "800x480",
        "wait:200,goto:files,Return,wait:900,click:300:470,wait:100,\
         goto:calendar,Return,wait:900,expect:screen=calendar&windows=2,\
         click:16:33,wait:900,expect:screen=calendar&windows=1",
    );
}

#[test]
fn files_of_the_desk_folder_stand_on_the_desk_and_open() {
    // The desk folder's files and folders are tiles after the apps. A text file opens in the Text
    // Editor, a folder in Files; both in a window.
    run_seeded(
        "desk-files",
        "800x480",
        "wait:1500,goto:memo.txt,Return,wait:900,expect:screen=editor&windows=1,\
         hold:Escape:1100,wait:900,expect:screen=home&windows=0,\
         goto:Stuff,Return,wait:900,expect:screen=files&windows=1",
        None,
        &|d| {
            std::fs::create_dir_all(d.join("desktop").join("Stuff")).unwrap();
            std::fs::write(d.join("desktop").join("memo.txt"), "hello").unwrap();
        },
    );
}

#[test]
fn a_folder_opens_in_a_new_window_from_files() {
    // Right click on the first icon, then the second entry: a window for that folder. Asked for a
    // second time it is the same window.
    run_seeded(
        "files-new-window",
        "800x480",
        "wait:1500,goto:Stuff,Return,wait:900,expect:screen=files&windows=1,\
         rclick:50:70,wait:200,Down,Return,wait:900,expect:screen=files&windows=2,\
         click:300:440,wait:200,goto:Stuff,Return,wait:900,expect:screen=files&windows=2,\
         rclick:50:70,wait:200,Down,Return,wait:900,expect:screen=files&windows=2",
        None,
        &|d| {
            std::fs::create_dir_all(d.join("desktop").join("Stuff").join("Inner")).unwrap();
        },
    );
}

#[test]
fn a_desk_file_opened_into_an_app_with_unsaved_work_asks_first() {
    // Sheet holds an unsaved number while other.csv is opened from the desk: the window comes to the
    // front with "Save changes?". Esc keeps the sheet; D (Don't Save) then opens the file.
    run_checked(
        "desk-unsaved",
        "800x480",
        "wait:1500,goto:mine.csv,Return,wait:900,expect:has=mine.csv&windows=1,\
         text:9,Return,wait:200,expect:has=unsaved,\
         click:20:400,wait:300,expect:screen=home,goto:other.csv,Return,wait:900,expect:has=mine.csv&has=unsaved&windows=1,\
         Escape,wait:200,expect:has=mine.csv&has=unsaved,\
         click:20:400,wait:300,expect:screen=home,goto:other.csv,Return,wait:900,D,wait:300,expect:has=other.csv&windows=1",
        None,
        &|d| {
            std::fs::create_dir_all(d.join("desktop")).unwrap();
            std::fs::write(d.join("desktop").join("mine.csv"), "1\n").unwrap();
            std::fs::write(d.join("desktop").join("other.csv"), "2\n").unwrap();
        },
        &|d| {
            assert_eq!(std::fs::read_to_string(d.join("desktop/mine.csv")).unwrap(), "1\n");
            assert_eq!(std::fs::read_to_string(d.join("desktop/other.csv")).unwrap(), "2\n");
        },
    );
}

#[test]
fn a_graph_file_on_the_desk_opens_in_graph() {
    run_checked(
        "desk-graph",
        "800x480",
        "wait:1500,goto:wave.graph,Return,wait:900,expect:screen=graph&has=sin(x)&windows=1",
        None,
        &|d| {
            std::fs::create_dir_all(d.join("desktop")).unwrap();
            std::fs::write(d.join("desktop").join("wave.graph"), "harbour-graph 1\ntitle: Wave\nmode: function\ny = sin(x)\n").unwrap();
        },
        &|_| {},
    );
}

#[test]
fn a_right_click_opens_a_menu_at_the_pointer_even_where_a_window_has_no_context_menu() {
    // Settings and the Calculator have no context menu of their own: on the desk the window's menu
    // opens where the pointer is (not from the strip); on empty desk and on an icon the Home menu does.
    run(
        "rclick-menu",
        "800x480",
        "wait:200,goto:settings,Return,wait:900,rclick:200:200,wait:200,expect:screen=settings&menu=1&menu_at=200x200,\
         Escape,wait:200,click:300:440,wait:200,\
         goto:calculator,Return,wait:900,rclick:100:100,wait:200,expect:screen=calculator&menu=1&menu_at=100x100,\
         Escape,wait:200,click:300:440,wait:200,rclick:300:440,wait:200,expect:screen=home&menu=1&menu_at=300x440",
    );
}

#[test]
fn several_tiles_are_marked_with_ctrl_clicks_a_band_and_select_all() {
    // The first column of icons stands at the right edge: x ~ 733..797, rows from y 24.
    run(
        "multi-select",
        "800x480",
        "wait:300,expect:sel=1,\
         click:765:50,cclick:765:106,expect:sel=2,\
         cclick:765:106,expect:sel=1,\
         click:300:440,wait:100,expect:sel=1,\
         drag:470:30:750:40,wait:200,expect:sel=4,\
         click:300:440,wait:100,expect:sel=1,\
         ctrl+a,wait:100,expect:sel=25,\
         Escape,wait:100,expect:sel=1",
    );
}

#[test]
fn a_file_dragged_onto_a_folder_of_the_desk_folder_moves_into_it() {
    // 25 apps fill the columns of 8 from the right edge: the folder "Box" is the 26th tile (column 3,
    // row 1: x 492..564, y 76..120) and "a.txt" the 27th (row 2: y 128..172).
    run_checked(
        "drop-into-folder",
        "800x480",
        "wait:1500,drag:520:150:520:98,wait:600,expect:screen=home",
        None,
        &|d| {
            std::fs::create_dir_all(d.join("desktop").join("Box")).unwrap();
            std::fs::write(d.join("desktop").join("a.txt"), "hello").unwrap();
        },
        &|d| {
            assert!(d.join("desktop/Box/a.txt").is_file(), "the file moved into the folder");
            assert!(!d.join("desktop/a.txt").exists(), "and is no longer on the desk");
        },
    );
}


#[test]
fn on_a_desk_the_app_name_opens_its_own_menu_and_the_app_s_entries_are_headings() {
    // Files in front. The strip: anchor (x 0..20), the app name at x 22.., then File / Edit / ... headings.
    // The name opens the standard menu (Help, Settings, Quit) under itself; a heading further right
    // opens the app's own entries; Esc closes either.
    run(
        "mac-menus",
        "800x480",
        "wait:200,goto:files,Return,wait:900,click:30:8,wait:100,expect:menu=1&menu_at=18x16,Escape,wait:100,expect:menu=0,\
         click:100:8,wait:100,expect:menu=1,Escape,wait:100,expect:menu=0&screen=files",
    );
}
