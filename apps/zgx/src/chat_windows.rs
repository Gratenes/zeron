//! The windows the main window's scripts declare (`ui.window`, `ui.windows`),
//! opened and closed as their states say, for as long as the main window is
//! open. A chat's own window (ui/screens/shell/windows.luau: a tab moved or
//! torn off the top bar) is Zeron's as the main window is: frameless, its
//! title bar Zeron's, on glass, Windows' caption buttons drawn by zgx. Any
//! other (a plugin's) has the platform's frame, as `zgx_run::follow_windows`
//! opens it.
//!
//! What zgx_run's follower doesn't do, and this does:
//! - Only a person closing a window (its ✕, Alt+F4) lets its item go
//!   (`open` set false, the script's `on_close`). Closed by quitting, or with
//!   the main window, it stays in the list, so it opens again at the next
//!   launch (`ui.persist`).
//! - Each chat window's title bar strip and buttons are told to the scripts
//!   (`window.<key>.titlebar_area`, `window.<key>.controls`, as
//!   `ui.window.titlebar_area` and `controls` are the main window's), so its
//!   tabs keep clear of the buttons.
//! - `chat_windows.focus` brings one to the front, shown (by its item's key,
//!   or "main").

use std::{cell::RefCell, collections::HashMap, rc::Rc};
use zgx_desktop::{Tabbing, WindowContext, WindowHandle, WindowOptions};
use zgx_script::{ScriptHost, Value};

/// A chat window's item key starts so (ui/screens/shell/windows.luau).
pub const CHAT_KEY: &str = "zeron-chat-";
/// Their frames are saved under this, then the key.
const AUTOSAVE: &str = "chat-window:";

/// The key of a `ui.windows` item's window (`windows<n>:<key>`), or the id of
/// a `ui.window` as declared.
pub fn key_of(id: &str) -> &str {
    match id.split_once(':') {
        Some((group, key)) if group.starts_with("windows") => key,
        _ => id,
    }
}

/// Whether window `id` is a chat's own (Zeron's chrome).
pub fn is_chat(id: &str) -> bool {
    key_of(id).starts_with(CHAT_KEY)
}

/// A chat window's options: Zeron's, as the main window's, at the size and
/// place the script gives.
fn chat_window(title: &str, width: f64, height: f64, autosave: Option<String>) -> WindowOptions {
    WindowOptions {
        title: if title.is_empty() { "Zeron".into() } else { title.into() },
        min_size: Some((420., 320.)),
        frame_autosave: autosave,
        // (Tabs of its own: never AppKit's.)
        tabbing: Tabbing::Disallowed,
        ..crate::zeron_window(width, height)
    }
}

fn rect(rect: Option<zgx::scene::Rect>) -> Value {
    rect.map_or(Value::Nil, |r| {
        let n = |v: f32| Value::Num(f64::from(v));
        Value::record(vec![("x", n(r.x)), ("y", n(r.y)), ("width", n(r.width)), ("height", n(r.height))])
    })
}

/// Follow `host`'s declared windows while the main window `cx` is open.
pub fn follow(cx: &mut WindowContext, host: &ScriptHost, inspect: bool) {
    let factory = cx.windows.clone();
    let runtime = cx.ui.runtime.clone();
    let open: Rc<RefCell<HashMap<String, WindowHandle>>> = Rc::default();
    // The main window, for `focus("main")`.
    let main = cx.window.clone();
    {
        let open = open.clone();
        host.action("chat_windows.focus", move |key| {
            let key = crate::auth::text(&key);
            let handle = if key == "main" || key.is_empty() {
                Some(main.clone())
            } else {
                open.borrow().iter().find(|(id, _)| key_of(id) == key).map(|(_, h)| h.clone())
            };
            if let Some(handle) = handle {
                handle.set_visible(true);
                handle.request_focus();
            }
        });
    }
    let (list, host_for) = (host.windows(), host.clone());
    let following = {
        let (open, runtime) = (open.clone(), runtime.clone());
        cx.ui.runtime.effect(move || {
            let windows = list.get();
            // Gone from the list (its item let go): closed.
            let gone: Vec<String> = open.borrow().keys().filter(|id| !windows.iter().any(|w| &w.id == *id)).cloned().collect();
            for id in gone {
                if let Some(handle) = open.borrow_mut().remove(&id) {
                    runtime.untracked(|| handle.close());
                }
            }
            for window in windows {
                let wanted = window.open.get().truthy();
                let shown = open.borrow().get(&window.id).is_some_and(|h| !h.is_closed());
                if wanted && !shown {
                    let handle = runtime.untracked(|| open_one(&factory, &host_for, &window, inspect));
                    open.borrow_mut().insert(window.id.clone(), handle);
                } else if !wanted
                    && shown
                    && let Some(handle) = open.borrow_mut().remove(&window.id)
                {
                    runtime.untracked(|| handle.close());
                }
            }
        })
    };
    // The main window closing closes them, their items kept (they reopen at
    // the next launch).
    let keep = RefCell::new(Some(following));
    cx.on_closed(move || {
        drop(keep.borrow_mut().take());
        for (_, handle) in open.borrow_mut().drain() {
            handle.close();
        }
    });
}

fn open_one(factory: &zgx_desktop::WindowFactory, host: &ScriptHost, window: &zgx_script::Window, inspect: bool) -> WindowHandle {
    let (min_size, max_size) = host.window_size_limits(&window.id);
    let extras = host.window_extras(&window.id);
    let chat = is_chat(&window.id);
    let options = if chat {
        WindowOptions {
            under_pointer: extras.under_pointer,
            ..chat_window(
                &window.title,
                window.width,
                window.height,
                Some(window.frame_autosave.clone().unwrap_or_else(|| format!("{AUTOSAVE}{}", key_of(&window.id)))),
            )
        }
    } else {
        WindowOptions {
            title: window.title.clone(),
            min_size,
            max_size,
            width: window.width,
            height: window.height,
            frame_autosave: window.frame_autosave.clone(),
            under_pointer: extras.under_pointer,
            tabbing: match window.tabbing.as_deref() {
                Some("preferred") => Tabbing::Preferred,
                Some("disallowed") => Tabbing::Disallowed,
                _ => Tabbing::Automatic,
            },
            ..Default::default()
        }
    };
    let options = WindowOptions {
        visible: extras.visible.as_ref().is_none_or(|v| v.with_untracked(Value::truthy)),
        ..options
    };
    let (host, state, id, title) = (host.clone(), window.open.clone(), window.id.clone(), window.title.clone());
    let (own, visible) = (extras.state.clone(), extras.visible.clone());
    factory.open(options, move |wcx| {
        #[cfg(target_os = "macos")]
        wcx.ui.input.set_drag_threshold(6.);
        // The app's shortcuts (⌘W, Ctrl+Tab, ⌘⇧T…) as menu actions its keys
        // chose: zgx hands them to the window they were pressed in, so this
        // one runs them too; the shell scopes the tab ones to the window
        // that is active (`windows.active()`).
        {
            let host = host.clone();
            wcx.on_menu_action(move |action| {
                host.run_command(&action.0);
            });
        }
        // Its own state, as its content reads it (`win`).
        if let Some(own) = own {
            let (active, shown, viewport) = (wcx.ui.observe_window_active(), wcx.ui.observe_shown(), wcx.viewport.clone());
            let keep = wcx.ui.runtime.effect(move || {
                for (state, now) in [(&own.active, Value::Bool(active.get())), (&own.shown, Value::Bool(shown.get()))] {
                    if state.with_untracked(|was| *was != now) {
                        state.set(now);
                    }
                }
                let (width, height) = viewport.get();
                let now = zgx_script::window_size_value(width, height);
                if own.size.with_untracked(|was| *was != now) {
                    own.size.set(now);
                }
            });
            wcx.on_closed(move || drop(keep));
        }
        if let Some(visible) = visible {
            let window = wcx.window.clone();
            let keep = wcx.ui.runtime.effect(move || window.set_visible(visible.get().truthy()));
            wcx.on_closed(move || drop(keep));
        }
        // Its title bar, told to its content (Windows' caption buttons at
        // the right, the traffic lights at the left, Linux's as the desktop
        // orders them).
        if chat {
            let key = key_of(&id).to_owned();
            let area = host.shared(&format!("window.{key}.titlebar_area"), Value::Nil);
            let controls = host.shared(&format!("window.{key}.controls"), Value::Nil);
            let (titlebar, buttons) = (wcx.window_info.titlebar_area.clone(), wcx.window_info.controls.clone());
            let keep = wcx.ui.runtime.effect(move || {
                area.set(rect(titlebar.get()));
                controls.set(rect(buttons.get()));
            });
            wcx.on_closed(move || drop(keep));
            // Its title, the chosen tab's chat's (`window.<key>.title`), as the
            // taskbar, the dock and Alt+Tab show it.
            let (title, window) = (host.shared(&format!("window.{key}.title"), Value::Nil).signal(), wcx.window.clone());
            let keep = wcx.ui.runtime.effect(move || {
                let title = crate::auth::text(&title.get());
                if !title.is_empty() {
                    window.set_title(title);
                }
            });
            wcx.on_closed(move || drop(keep));
        }
        // A person closing it lets its item go; closed any other way (a quit,
        // the main window closing), it's kept for the next launch.
        let asked = Rc::new(std::cell::Cell::new(false));
        let asking = asked.clone();
        wcx.on_close_requested(move || {
            asking.set(true);
            true
        });
        // (Its `open` as the scripts' last load declared it: a reload since it
        // opened (Reload interface, a template switched) declares it anew.)
        let (list, closing) = (host.windows(), id.clone());
        wcx.on_closed(move || {
            if !asked.get() {
                return;
            }
            let open = list.with_untracked(|list| list.iter().find(|w| w.id == closing).map(|w| w.open.clone()));
            for state in open.into_iter().chain([state]) {
                if state.with_untracked(Value::truthy) {
                    state.set(Value::Bool(false));
                }
            }
        });
        let handle = wcx.render(host.window_view(&id));
        // Devtools reach it too, while it's open (`zgx inspect`'s `window`).
        if inspect {
            let session = zgx_script::inspect::Session::new(&wcx.ui, handle, &host, Some(wcx.inspector.clone()));
            zgx_script::inspect::register_window(&id, &title, session);
            let forget = id.clone();
            wcx.on_closed(move || zgx_script::inspect::forget_window(&forget));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_windows_key_is_told_from_its_id() {
        assert_eq!(key_of("windows0:zeron-chat-1a2b"), "zeron-chat-1a2b");
        assert_eq!(key_of("windows12:zeron-chat-1a2b"), "zeron-chat-1a2b");
        assert_eq!(key_of("settings"), "settings");
        assert!(is_chat("windows0:zeron-chat-1a2b"));
        assert!(!is_chat("windows0:inspector"));
        assert!(!is_chat("zeron-chat"));
    }

    #[test]
    fn a_chat_window_is_zerons_and_out_of_appkits_tabs() {
        let options = chat_window("Fix the build", 900., 700., Some("chat-window:zeron-chat-1".into()));
        assert_eq!(options.titlebar, zgx_desktop::Titlebar::Inset);
        assert_eq!(options.decorations, cfg!(target_os = "macos"));
        assert!(options.glass.is_some());
        assert_eq!(options.tabbing, Tabbing::Disallowed);
        assert_eq!(options.frame_autosave.as_deref(), Some("chat-window:zeron-chat-1"));
        assert_eq!((options.width, options.height), (900., 700.));
        assert_eq!(chat_window("", 1., 1., None).title, "Zeron");
    }
}
