//! The host's tray icon, shown while pinned sessions run and no window is
//! attached: the count, "Open OLUZA Shell" and "Stop all pinned sessions". It
//! runs a hidden window and its message loop on a thread of its own.
use std::{cell::RefCell, thread::JoinHandle};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Shell::{
            Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
            NOTIFYICONDATAW,
        },
        WindowsAndMessaging::{
            AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
            DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW, PostMessageW,
            PostQuitMessage, RegisterClassW, SetForegroundWindow, TrackPopupMenu, TranslateMessage,
            HICON, IDI_APPLICATION, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG, TPM_RETURNCMD,
            TPM_RIGHTBUTTON, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONDBLCLK,
            WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW,
        },
    },
};

const SHOW: u32 = WM_APP + 1;
const HIDE: u32 = WM_APP + 2;
const CALLBACK: u32 = WM_APP + 3;
const OPEN: usize = 1;
const STOP_ALL: usize = 2;

type Action = Box<dyn Fn() + Send>;

struct State {
    stop_all: Action,
    open: Action,
    count: usize,
    arabic: bool,
    shown: bool,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// The menu's first line, in the interface language.
pub(crate) fn count_text(count: usize, arabic: bool) -> String {
    if arabic {
        match count {
            1 => "جلسة مثبتة واحدة قيد التشغيل".into(),
            2 => "جلستان مثبتتان قيد التشغيل".into(),
            3..=10 => format!("{count} جلسات مثبتة قيد التشغيل"),
            _ => format!("{count} جلسة مثبتة قيد التشغيل"),
        }
    } else if count == 1 {
        "1 pinned session running".into()
    } else {
        format!("{count} pinned sessions running")
    }
}

fn open_text(arabic: bool) -> &'static str {
    if arabic {
        "فتح OLUZA Shell"
    } else {
        "Open OLUZA Shell"
    }
}

fn stop_text(arabic: bool) -> &'static str {
    if arabic {
        "إيقاف كل الجلسات المثبتة"
    } else {
        "Stop all pinned sessions"
    }
}

fn icon_data(window: HWND) -> NOTIFYICONDATAW {
    // SAFETY: NOTIFYICONDATAW is plain data; all-zero is a valid empty value.
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = window;
    data.uID = 1;
    data
}

/// The app's own icon (resource 32512, as Tauri embeds it), or Windows' default.
fn app_icon() -> HICON {
    // SAFETY: a null module name means this executable; the id is an integer resource.
    unsafe {
        let icon = LoadIconW(GetModuleHandleW(std::ptr::null()), 32512 as _);
        if icon.is_null() {
            LoadIconW(std::ptr::null_mut(), IDI_APPLICATION)
        } else {
            icon
        }
    }
}

fn update_icon(window: HWND, state: &mut State) {
    let mut data = icon_data(window);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = CALLBACK;
    data.hIcon = app_icon();
    let tip = format!("OLUZA Shell · {}", count_text(state.count, state.arabic));
    for (slot, unit) in data.szTip.iter_mut().zip(tip.encode_utf16().take(127)) {
        *slot = unit;
    }
    let action = if state.shown { NIM_MODIFY } else { NIM_ADD };
    // SAFETY: `data` describes this thread's window.
    if unsafe { Shell_NotifyIconW(action, &data) } != 0 {
        state.shown = true;
    }
}

fn remove_icon(window: HWND, state: &mut State) {
    if state.shown {
        let data = icon_data(window);
        // SAFETY: as above.
        unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
        state.shown = false;
    }
}

fn show_menu(window: HWND, count: usize, arabic: bool) -> usize {
    // SAFETY: the menu is created, shown and destroyed on this thread, and every
    // string outlives the call that copies it.
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return 0;
        }
        let count = wide(&count_text(count, arabic));
        let open = wide(open_text(arabic));
        let stop = wide(stop_text(arabic));
        AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, count.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING, OPEN, open.as_ptr());
        AppendMenuW(menu, MF_STRING, STOP_ALL, stop.as_ptr());
        let mut at = POINT { x: 0, y: 0 };
        GetCursorPos(&mut at);
        // Without this the menu stays open when the user clicks elsewhere.
        SetForegroundWindow(window);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            at.x,
            at.y,
            0,
            window,
            std::ptr::null(),
        );
        DestroyMenu(menu);
        chosen as usize
    }
}

fn run_action(which: usize) {
    STATE.with(|cell| {
        if let Some(state) = cell.try_borrow().ok().as_ref().and_then(|s| s.as_ref()) {
            match which {
                OPEN => (state.open)(),
                STOP_ALL => (state.stop_all)(),
                _ => {}
            }
        }
    });
}

/// What the window does once the state is no longer borrowed: the menu and
/// `DestroyWindow` run the message loop again, which re-enters `procedure`.
enum After {
    Done,
    Default,
    Menu(usize, bool),
    Run(usize),
    Destroy,
    Quit,
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let after = STATE.with(|cell| {
        let Ok(mut cell) = cell.try_borrow_mut() else {
            return After::Default;
        };
        let Some(state) = cell.as_mut() else {
            return After::Default;
        };
        match message {
            SHOW => {
                state.count = wparam;
                state.arabic = lparam == 1;
                update_icon(window, state);
                After::Done
            }
            HIDE => {
                remove_icon(window, state);
                After::Done
            }
            CALLBACK => match (lparam & 0xffff) as u32 {
                WM_RBUTTONUP | WM_CONTEXTMENU | WM_LBUTTONUP => {
                    After::Menu(state.count, state.arabic)
                }
                WM_LBUTTONDBLCLK => After::Run(OPEN),
                _ => After::Done,
            },
            WM_CLOSE => {
                remove_icon(window, state);
                After::Destroy
            }
            WM_DESTROY => {
                remove_icon(window, state);
                After::Quit
            }
            _ => After::Default,
        }
    });
    match after {
        After::Done => 0,
        After::Menu(count, arabic) => {
            run_action(show_menu(window, count, arabic));
            0
        }
        After::Run(which) => {
            run_action(which);
            0
        }
        // SAFETY: this thread owns the window.
        After::Destroy => {
            unsafe { DestroyWindow(window) };
            0
        }
        // SAFETY: ends this thread's message loop.
        After::Quit => {
            unsafe { PostQuitMessage(0) };
            0
        }
        // SAFETY: the default handling of a message this window doesn't use.
        After::Default => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

pub(crate) struct Tray {
    window: usize,
    thread: Option<JoinHandle<()>>,
}

impl Tray {
    /// Starts the tray thread and its hidden window. `None` if Windows refused.
    pub(crate) fn start(stop_all: Action, open: Action) -> Option<Self> {
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("oluza-host-tray".into())
            .spawn(move || {
                let class = wide("OLUZA.Shell.SessionHost");
                // SAFETY: the class and window are registered and created on this
                // thread, whose message loop serves them until WM_QUIT.
                unsafe {
                    let instance = GetModuleHandleW(std::ptr::null());
                    let mut definition: WNDCLASSW = std::mem::zeroed();
                    definition.lpfnWndProc = Some(procedure);
                    definition.hInstance = instance;
                    definition.lpszClassName = class.as_ptr();
                    RegisterClassW(&definition);
                    let window = CreateWindowExW(
                        0,
                        class.as_ptr(),
                        class.as_ptr(),
                        0,
                        0,
                        0,
                        0,
                        0,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        instance,
                        std::ptr::null(),
                    );
                    if window.is_null() {
                        let _ = ready_tx.send(None);
                        return;
                    }
                    STATE.with(|cell| {
                        *cell.borrow_mut() = Some(State {
                            stop_all,
                            open,
                            count: 0,
                            arabic: false,
                            shown: false,
                        })
                    });
                    let _ = ready_tx.send(Some(window as usize));
                    let mut message: MSG = std::mem::zeroed();
                    while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                        TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
            })
            .ok()?;
        let window = ready_rx.recv().ok().flatten()?;
        Some(Self {
            window,
            thread: Some(thread),
        })
    }

    fn post(&self, message: u32, wparam: usize, lparam: isize) {
        // SAFETY: posting to a window this tray created; a gone window just fails.
        unsafe { PostMessageW(self.window as HWND, message, wparam, lparam) };
    }

    /// Shows (or updates) the icon with `count` sessions; hides it at zero.
    pub(crate) fn show(&self, count: usize, language: &str) {
        if count == 0 {
            self.hide();
        } else {
            self.post(SHOW, count, isize::from(language == "ar"));
        }
    }

    pub(crate) fn hide(&self) {
        self.post(HIDE, 0, 0);
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.post(WM_CLOSE, 0, 0);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
