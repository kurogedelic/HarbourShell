//! Harbour's loading screen (bootscreen.rs): with HARBOUR_BOOT_SHOT, a headless 320 x 170 run
//! shows it while loading and saves each step. The bar only moves forward, ends full, and the
//! screen is in the theme Harbour is set to.

use std::path::{Path, PathBuf};
use std::process::Command;

use harbour_shell::bootscreen::BAR;

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("harbour-boot-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    for sub in ["data", "agent", "shots", "boot", "ime"] {
        std::fs::create_dir_all(d.join(sub)).unwrap();
    }
    std::fs::write(d.join("config.json"), "{}").unwrap();
    d
}

/// Run Harbour headless; returns the boot shots in order.
fn run(name: &str, size: &str) -> Vec<Vec<u8>> {
    run_cfg(name, size, "{}")
}

/// [`run`] with Harbour's settings (`config.json` text).
fn run_cfg(name: &str, size: &str, config: &str) -> Vec<Vec<u8>> {
    let d = scratch(name);
    std::fs::write(d.join("config.json"), config).unwrap();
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
        .env("HARBOUR_BOOT_SHOT", d.join("boot"))
        .env("HARBOUR_SCRIPT", "wait:100")
        .env("HARBOUR_ORDER_FILE", d.join("order.txt"))
        .output()
        .expect("run harbour-shell");
    assert!(out.status.success(), "{name}: exit {:?}\n{}", out.status.code(), String::from_utf8_lossy(&out.stderr));
    let mut shots = Vec::new();
    while let Ok(b) = std::fs::read(d.join("boot").join(format!("boot-{}.bmp", shots.len()))) {
        shots.push(b);
    }
    let _ = std::fs::remove_dir_all(&d);
    shots
}

/// Pixel (x, y) of a 32-bit BMP as written by SDL (rows bottom-up), as 0xRRGGBB.
fn pixel(bmp: &[u8], x: usize, y: usize) -> u32 {
    let u32_at = |i: usize| u32::from_le_bytes(bmp[i..i + 4].try_into().unwrap());
    let (off, w, h) = (u32_at(10) as usize, u32_at(18) as usize, u32_at(22) as i32);
    assert_eq!(u16::from_le_bytes([bmp[28], bmp[29]]), 32);
    let row = if h > 0 { h as usize - 1 - y } else { y };
    u32_at(off + (row * w + x) * 4) & 0xFF_FFFF
}

/// How many pixels of the bar's middle row are filled (the colour of its frame).
fn filled(bmp: &[u8]) -> usize {
    let (x, y, w, h) = (BAR.0 as usize, BAR.1 as usize, BAR.2 as usize, BAR.3 as usize);
    let ink = pixel(bmp, x, y + h / 2);
    (x + 1..x + w - 1).filter(|&i| pixel(bmp, i, y + h / 2) == ink).count()
}

#[test]
fn the_bar_goes_forward_to_full_while_harbour_loads() {
    let shots = run("fresh", "320x170");
    assert!(shots.len() >= 4, "{} boot shots", shots.len());
    let fills: Vec<usize> = shots.iter().map(|b| filled(b)).collect();
    assert!(fills.windows(2).all(|w| w[0] < w[1]), "{fills:?}");
    assert_eq!(*fills.last().unwrap(), BAR.2 as usize - 2, "{fills:?}");
    // A quarter in when the display is up (the process start, SDL and sound come first).
    assert!(fills[0] > 20 && fills[0] < 40, "{fills:?}");
}

#[test]
fn only_the_cardputer_size_has_a_boot_screen() {
    assert!(run("desk", "800x480").is_empty());
    assert!(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/images/splash.png").exists());
}

#[test]
fn the_boot_screen_is_in_the_theme_harbour_is_set_to() {
    // Theme 2 is Mobile (background #B1C594); the default (Multicolor) is light grey, Amber orange.
    let rgb = |v: u32| ((v >> 16) as i32, ((v >> 8) & 255) as i32, (v & 255) as i32);
    let near = |a: (i32, i32, i32), b: (i32, i32, i32)| (a.0 - b.0).abs() < 9 && (a.1 - b.1).abs() < 5 && (a.2 - b.2).abs() < 9;
    let mobile = run_cfg("mobile", "320x170", r#"{"harbour_theme": 2}"#);
    assert!(near(rgb(pixel(&mobile[0], 2, 2)), (0xB1, 0xC5, 0x94)), "{:06x}", pixel(&mobile[0], 2, 2));
    let inverted = run_cfg("mobile-inv", "320x170", r#"{"harbour_theme": 2, "harbour_theme_invert": 1}"#);
    assert!(near(rgb(pixel(&inverted[0], 2, 2)), (0x2A, 0x4B, 0x3D)), "{:06x}", pixel(&inverted[0], 2, 2));
    let multicolor = run("multicolor", "320x170");
    assert!(near(rgb(pixel(&multicolor[0], 2, 2)), (0xDE, 0xDE, 0xDE)), "{:06x}", pixel(&multicolor[0], 2, 2));
    let amber = run_cfg("amber", "320x170", r#"{"harbour_theme": 0}"#);
    assert!(near(rgb(pixel(&amber[0], 2, 2)), (0xE5, 0x8E, 0x2D)), "{:06x}", pixel(&amber[0], 2, 2));
}
