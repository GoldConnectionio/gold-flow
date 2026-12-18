//! Gold Flow hotkey watchdog.
//!
//! Windows can drop a global keyboard hook's events (a busy system, a
//! full-screen app, the hook timing out), so a press of the dictation
//! shortcut sometimes never reaches Handy's key listener. That was the main
//! reason Gold Flow v1 felt unreliable.
//!
//! The watchdog reads the physical key state on its own every few
//! milliseconds. When the dictation shortcut is held and the listener has not
//! reported the press within [`MISS_AFTER`], the watchdog sends the press
//! itself (and the release when the keys come up), counts a miss and raises a
//! warning, so the tray turns to its warning state with the reason. Every
//! press is counted, so Gold Flow can show "key presses caught N of N".

use serde::Serialize;
use specta::Type;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Presses the key listener reported itself.
static CAUGHT: AtomicU64 = AtomicU64::new(0);
/// Presses only the watchdog saw (and sent on).
static MISSED: AtomicU64 = AtomicU64::new(0);
/// The listener's view: the dictation shortcut is down.
static LISTENER_DOWN: AtomicBool = AtomicBool::new(false);
/// The watchdog sent the current press, so it also owns the release.
static WATCHDOG_OWNS_PRESS: AtomicBool = AtomicBool::new(false);
/// The watchdog already sent a release the listener may still report.
static SWALLOW_RELEASE: AtomicBool = AtomicBool::new(false);
/// Off while the user records a new shortcut in Settings.
static SUSPENDED: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Set while the watchdog itself calls the shortcut handler.
    static SENDING: Cell<bool> = const { Cell::new(false) };
}

/// The binding the watchdog guards.
pub const WATCHED_BINDING: &str = "transcribe";

#[derive(Clone, Copy, Debug, Serialize, Type)]
pub struct HotkeyStats {
    /// Presses the key listener caught.
    pub caught: u64,
    /// All presses: caught plus the ones only the watchdog saw.
    pub total: u64,
}

pub fn stats() -> HotkeyStats {
    let caught = CAUGHT.load(Ordering::Relaxed);
    let missed = MISSED.load(Ordering::Relaxed);
    HotkeyStats {
        caught,
        total: caught + missed,
    }
}

/// "Caught 41 of 42 key presses" style detail for the warning.
#[cfg_attr(not(windows), allow(dead_code))]
fn stats_detail() -> String {
    let s = stats();
    format!("Key presses caught: {} of {}", s.caught, s.total)
}

pub fn set_suspended(suspended: bool) {
    SUSPENDED.store(suspended, Ordering::SeqCst);
}

/// Called by the shortcut handler for every event of the watched binding.
/// Returns false when the event must be dropped because the watchdog already
/// owns this press (the listener reported it late).
pub fn on_listener_event(is_pressed: bool) -> bool {
    if SENDING.with(Cell::get) {
        return true;
    }
    if is_pressed {
        SWALLOW_RELEASE.store(false, Ordering::SeqCst);
    } else if SWALLOW_RELEASE.swap(false, Ordering::SeqCst) {
        LISTENER_DOWN.store(false, Ordering::SeqCst);
        return false;
    }
    if WATCHDOG_OWNS_PRESS.load(Ordering::SeqCst) {
        if is_pressed && !LISTENER_DOWN.swap(true, Ordering::SeqCst) {
            // Late, not lost: count it as caught after all.
            MISSED.fetch_sub(1, Ordering::Relaxed);
            CAUGHT.fetch_add(1, Ordering::Relaxed);
        }
        if !is_pressed {
            LISTENER_DOWN.store(false, Ordering::SeqCst);
        }
        return false;
    }
    if is_pressed {
        // Key repeat sends more presses while held: count the first only.
        if !LISTENER_DOWN.swap(true, Ordering::SeqCst) {
            CAUGHT.fetch_add(1, Ordering::Relaxed);
        }
    } else {
        LISTENER_DOWN.store(false, Ordering::SeqCst);
    }
    true
}

#[tauri::command]
#[specta::specta]
pub fn get_hotkey_stats() -> HotkeyStats {
    stats()
}

/// Virtual-key codes that satisfy one part of a shortcut ("ctrl" is either
/// Ctrl key). `None` when the watchdog cannot read that key (such as Fn).
#[cfg_attr(not(windows), allow(dead_code))]
fn virtual_keys(part: &str) -> Option<Vec<i32>> {
    let p = part.trim().to_lowercase();
    let keys = match p.as_str() {
        "ctrl" | "control" => vec![0x11],
        "lctrl" | "leftctrl" | "controlleft" => vec![0xA2],
        "rctrl" | "rightctrl" | "controlright" => vec![0xA3],
        "alt" | "option" => vec![0x12],
        "lalt" | "leftalt" | "altleft" => vec![0xA4],
        "ralt" | "rightalt" | "altright" | "altgr" => vec![0xA5],
        "shift" => vec![0x10],
        "lshift" | "leftshift" | "shiftleft" => vec![0xA0],
        "rshift" | "rightshift" | "shiftright" => vec![0xA1],
        "super" | "win" | "windows" | "meta" | "command" | "cmd" => vec![0x5B, 0x5C],
        "space" => vec![0x20],
        "enter" | "return" => vec![0x0D],
        "tab" => vec![0x09],
        "escape" | "esc" => vec![0x1B],
        "capslock" | "caps" => vec![0x14],
        "backspace" => vec![0x08],
        "insert" => vec![0x2D],
        "delete" => vec![0x2E],
        "home" => vec![0x24],
        "end" => vec![0x23],
        "pageup" => vec![0x21],
        "pagedown" => vec![0x22],
        "up" => vec![0x26],
        "down" => vec![0x28],
        "left" => vec![0x25],
        "right" => vec![0x27],
        _ => {
            let bytes = p.as_bytes();
            if bytes.len() == 1 && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
                vec![bytes[0].to_ascii_uppercase() as i32]
            } else if let Some(n) = p.strip_prefix('f').and_then(|n| n.parse::<i32>().ok()) {
                if (1..=24).contains(&n) {
                    vec![0x70 + n - 1]
                } else {
                    return None;
                }
            } else {
                return None;
            }
        }
    };
    Some(keys)
}

/// Each part of the shortcut as the keys that satisfy it, or `None` when any
/// part cannot be watched.
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_binding(binding: &str) -> Option<Vec<Vec<i32>>> {
    let parts: Vec<_> = binding
        .split('+')
        .filter(|p| !p.trim().is_empty())
        .collect();
    if parts.is_empty() {
        return None;
    }
    parts.into_iter().map(virtual_keys).collect()
}

#[cfg(windows)]
pub fn start(app: tauri::AppHandle) {
    std::thread::Builder::new()
        .name("hotkey-watchdog".into())
        .spawn(move || windows_impl::run(app))
        .map(|_| ())
        .unwrap_or_else(|e| log::error!("Failed to start the hotkey watchdog: {e}"));
}

#[cfg(not(windows))]
pub fn start(_app: tauri::AppHandle) {}

#[cfg(windows)]
mod windows_impl {
    use super::*;
    use crate::notices::{self, Notice, NoticeCode, NoticeSource};
    use crate::settings::get_settings;
    use std::time::{Duration, Instant};
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

    /// How often the keys are read.
    const POLL: Duration = Duration::from_millis(8);
    /// A press the listener has not reported by now is a miss. Listener
    /// events normally arrive within a few milliseconds.
    const MISS_AFTER: Duration = Duration::from_millis(100);
    /// The listener still says "down" this long after the keys came up: the
    /// release was lost.
    const STUCK_AFTER: Duration = Duration::from_millis(300);
    /// How often the binding is re-read from settings.
    const REREAD: Duration = Duration::from_secs(1);

    /// Modifier keys: down but not in the shortcut means a different shortcut.
    const MODIFIERS: &[&[i32]] = &[&[0x11], &[0x12], &[0x10], &[0x5B, 0x5C]];

    fn is_down(vk: i32) -> bool {
        // The high bit is set while the key is physically down.
        unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
    }

    fn chord_down(parts: &[Vec<i32>]) -> bool {
        if !parts.iter().all(|alts| alts.iter().any(|&vk| is_down(vk))) {
            return false;
        }
        // Ctrl+Shift+Space is not Ctrl+Space.
        MODIFIERS.iter().all(|modifier| {
            let in_binding = parts.iter().any(|alts| {
                alts.iter().any(|vk| modifier.contains(vk))
                    || modifier
                        .iter()
                        .any(|m| side_of(*m).iter().any(|s| alts.contains(s)))
            });
            in_binding || !modifier.iter().any(|&vk| is_down(vk))
        })
    }

    /// Left/right codes of a generic modifier.
    fn side_of(vk: i32) -> &'static [i32] {
        match vk {
            0x11 => &[0xA2, 0xA3],
            0x12 => &[0xA4, 0xA5],
            0x10 => &[0xA0, 0xA1],
            _ => &[],
        }
    }

    fn send(app: &tauri::AppHandle, binding: &str, is_pressed: bool) {
        SENDING.with(|s| s.set(true));
        crate::shortcut::handler::handle_shortcut_event(app, WATCHED_BINDING, binding, is_pressed);
        SENDING.with(|s| s.set(false));
    }

    pub fn run(app: tauri::AppHandle) {
        let mut binding = String::new();
        let mut parts: Option<Vec<Vec<i32>>> = None;
        let mut last_read: Option<Instant> = None;
        let mut held_since: Option<Instant> = None;
        let mut caught_at_press = 0u64;
        let mut released_at: Option<Instant> = None;

        log::info!("Gold Flow hotkey watchdog started");
        loop {
            std::thread::sleep(POLL);

            if last_read.is_none_or(|t| t.elapsed() >= REREAD) {
                last_read = Some(Instant::now());
                let settings = get_settings(&app);
                let current = settings
                    .bindings
                    .get(WATCHED_BINDING)
                    .map(|b| b.current_binding.clone())
                    .unwrap_or_default();
                let watched = matches!(
                    settings.keyboard_implementation,
                    crate::settings::KeyboardImplementation::HandyKeys
                        | crate::settings::KeyboardImplementation::Tauri
                );
                if current != binding || !watched {
                    binding = current;
                    parts = if watched {
                        parse_binding(&binding)
                    } else {
                        None
                    };
                    if parts.is_none() {
                        log::info!("Hotkey watchdog: cannot watch '{}'", binding);
                    }
                }
            }

            let Some(chord) = parts.as_ref() else {
                continue;
            };
            if SUSPENDED.load(Ordering::SeqCst) {
                held_since = None;
                continue;
            }

            let down = chord_down(chord);
            match (down, held_since) {
                (true, None) => {
                    held_since = Some(Instant::now());
                    caught_at_press = CAUGHT.load(Ordering::Relaxed);
                    released_at = None;
                }
                (true, Some(since)) => {
                    let listener_saw_it = LISTENER_DOWN.load(Ordering::SeqCst)
                        || CAUGHT.load(Ordering::Relaxed) != caught_at_press;
                    if !listener_saw_it
                        && !WATCHDOG_OWNS_PRESS.load(Ordering::SeqCst)
                        && since.elapsed() >= MISS_AFTER
                    {
                        MISSED.fetch_add(1, Ordering::Relaxed);
                        WATCHDOG_OWNS_PRESS.store(true, Ordering::SeqCst);
                        log::warn!(
                            "Hotkey watchdog: the listener missed '{}'; sending it ({})",
                            binding,
                            stats_detail()
                        );
                        send(&app, &binding, true);
                        notices::raise_without_overlay(
                            &app,
                            Notice::new(NoticeCode::HotkeyMissed, NoticeSource::Hotkey)
                                .with_detail(stats_detail()),
                        );
                    }
                }
                (false, Some(_)) => {
                    held_since = None;
                    released_at = Some(Instant::now());
                    if WATCHDOG_OWNS_PRESS.swap(false, Ordering::SeqCst) {
                        // The listener saw the press late, so its release
                        // is still to come: drop it.
                        if LISTENER_DOWN.load(Ordering::SeqCst) {
                            SWALLOW_RELEASE.store(true, Ordering::SeqCst);
                        }
                        send(&app, &binding, false);
                        LISTENER_DOWN.store(false, Ordering::SeqCst);
                        released_at = None;
                    }
                }
                (false, None) => {
                    // A release the listener never reported leaves a
                    // push-to-talk recording running: end it.
                    if let Some(at) = released_at {
                        if !LISTENER_DOWN.load(Ordering::SeqCst) {
                            released_at = None;
                        } else if at.elapsed() >= STUCK_AFTER {
                            log::warn!(
                                "Hotkey watchdog: release of '{}' was lost; sending it",
                                binding
                            );
                            released_at = None;
                            LISTENER_DOWN.store(false, Ordering::SeqCst);
                            SWALLOW_RELEASE.store(true, Ordering::SeqCst);
                            send(&app, &binding, false);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_shortcuts() {
        assert_eq!(
            parse_binding("ctrl+space"),
            Some(vec![vec![0x11], vec![0x20]])
        );
        assert_eq!(
            parse_binding("ctrl+super"),
            Some(vec![vec![0x11], vec![0x5B, 0x5C]])
        );
        assert_eq!(parse_binding("f13"), Some(vec![vec![0x7C]]));
        assert_eq!(parse_binding("alt+k"), Some(vec![vec![0x12], vec![0x4B]]));
    }

    #[test]
    fn unknown_keys_turn_the_watchdog_off_for_that_shortcut() {
        assert_eq!(parse_binding("fn"), None);
        assert_eq!(parse_binding(""), None);
    }
}
