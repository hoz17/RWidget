use crate::{library::system_dir, wide};
use std::{
    cell::RefCell,
    collections::VecDeque,
    ffi::OsString,
    mem::{size_of, zeroed},
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    process::Command,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{DataExchange::COPYDATASTRUCT, LibraryLoader::GetModuleHandleW, Registry::*},
    UI::{
        Controls::{Dialogs::*, WM_MOUSELEAVE},
        Input::KeyboardAndMouse::*,
        Shell::*,
        WindowsAndMessaging::*,
    },
};
const CLASS: &str = "RWidget.Desktop.1";
const HOST: &str = "RWidget · Manager";
const TRAY: u32 = WM_APP + 1;
const WAKE: u32 = WM_APP + 2;
const SHOW_MENU: u32 = WM_APP + 3;
const FILE_ID: usize = 0x52574754;
pub enum Event {
    Input(HWND, u32, WPARAM, LPARAM),
    Menu,
    Open(PathBuf),
    RestoreTray,
    Display,
    Exit,
}
thread_local! {
    static EVENTS:RefCell<VecDeque<Event>>=const{RefCell::new(VecDeque::new())};
    static TASKBAR:u32=unsafe{RegisterWindowMessageW(wide("TaskbarCreated").as_ptr())};
}
pub fn next_event() -> Option<Event> {
    EVENTS.with_borrow_mut(|q| q.pop_front())
}
pub(crate) fn enqueue(event: Event) {
    EVENTS.with_borrow_mut(|q| {
        if q.len() < 512 {
            q.push_back(event)
        }
    });
}

// A native modal dialog can dispatch messages recursively. Never borrow the app
// here. Copy event payloads while Windows owns them, then drain on the UI loop.
unsafe extern "system" fn procedure(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg >= 0xc000 && TASKBAR.with(|id| msg == *id) {
        enqueue(Event::RestoreTray);
        PostMessageW(h, WAKE, 0, 0);
        return 0;
    }
    match msg {
        WM_COPYDATA if l != 0 => {
            let copy = &*(l as *const COPYDATASTRUCT);
            if copy.dwData != FILE_ID
                || copy.cbData > 65534
                || copy.cbData < 2
                || !copy.cbData.is_multiple_of(2)
                || copy.lpData.is_null()
            {
                return 0;
            }
            let data =
                std::slice::from_raw_parts(copy.lpData.cast::<u16>(), copy.cbData as usize / 2);
            let path = PathBuf::from(OsString::from_wide(data));
            if path.is_absolute() && crate::ini::local(&path) {
                enqueue(Event::Open(path));
                PostMessageW(h, WAKE, 0, 0);
                return 1;
            }
        }
        WM_DROPFILES => {
            let drop = w as HDROP;
            for i in 0..DragQueryFileW(drop, u32::MAX, null_mut(), 0).min(32) {
                let mut buf = vec![0u16; 32768];
                let len = DragQueryFileW(drop, i, buf.as_mut_ptr(), buf.len() as u32);
                enqueue(Event::Open(PathBuf::from(OsString::from_wide(
                    &buf[..len as usize],
                ))));
            }
            DragFinish(drop);
            PostMessageW(h, WAKE, 0, 0);
        }
        SHOW_MENU => enqueue(Event::Menu),
        TRAY => {
            if matches!(l as u32, WM_RBUTTONUP | WM_LBUTTONUP) {
                enqueue(Event::Menu);
                PostMessageW(h, WAKE, 0, 0);
            }
        }
        WM_DISPLAYCHANGE => {
            enqueue(Event::Display);
            PostMessageW(h, WAKE, 0, 0);
        }
        WM_ENDSESSION if w != 0 => {
            enqueue(Event::Exit);
            PostMessageW(h, WAKE, 0, 0);
        }
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as isize,
        WM_TIMER | WM_LBUTTONUP | WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_MBUTTONUP
        | WM_RBUTTONUP | WM_MOUSEMOVE | WM_MOUSELEAVE | WM_MOUSEWHEEL | WM_CAPTURECHANGED
        | WM_CLOSE | WM_KEYDOWN => {
            enqueue(Event::Input(h, msg, w, l));
            if msg == WM_CLOSE {
                PostMessageW(h, WAKE, 0, 0);
            }
        }
        _ => return DefWindowProcW(h, msg, w, l),
    }
    0
}
pub fn forward(paths: &[PathBuf]) -> Result<bool, String> {
    unsafe {
        let h = FindWindowW(wide(CLASS).as_ptr(), wide(HOST).as_ptr());
        if h.is_null() {
            return Ok(false);
        }
        if paths.is_empty() {
            PostMessageW(h, SHOW_MENU, 0, 0);
        }
        for p in paths {
            let p = std::path::absolute(p).map_err(|e| e.to_string())?;
            let mut data = wide(&p.to_string_lossy());
            data.pop();
            let copy = COPYDATASTRUCT {
                dwData: FILE_ID,
                cbData: (2 * data.len()) as u32,
                lpData: data.as_mut_ptr().cast(),
            };
            let mut result = 0;
            if SendMessageTimeoutW(
                h,
                WM_COPYDATA,
                0,
                &copy as *const _ as isize,
                SMTO_ABORTIFHUNG,
                3000,
                &mut result,
            ) == 0
                || result == 0
            {
                return Err("Phiên RWidget đang chạy không nhận được tệp".into());
            }
        }
        Ok(true)
    }
}
pub fn register() -> Result<(), String> {
    unsafe {
        let name = wide(CLASS);
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(procedure),
            hInstance: GetModuleHandleW(null()),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: name.as_ptr(),
            ..zeroed()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(())
    }
}
pub struct Window(pub HWND);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}
impl Window {
    pub fn create(title: Option<&str>) -> Result<Self, String> {
        unsafe {
            let ex = if title.is_some() {
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_ACCEPTFILES
            } else {
                WS_EX_TOOLWINDOW
            };
            let h = CreateWindowExW(
                ex,
                wide(CLASS).as_ptr(),
                wide(title.unwrap_or(HOST)).as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            if h.is_null() {
                return Err(std::io::Error::last_os_error().to_string());
            }
            Ok(Self(h))
        }
    }
    pub fn timer(&self, ms: Option<u32>) {
        unsafe {
            KillTimer(self.0, 1);
            if let Some(ms) = ms {
                SetTimer(self.0, 1, ms, None);
            }
        }
    }
    pub fn settings(&self, z: i32, through: bool) {
        unsafe {
            let style = GetWindowLongPtrW(self.0, GWL_EXSTYLE) as u32;
            let next = if through {
                style | WS_EX_TRANSPARENT
            } else {
                style & !WS_EX_TRANSPARENT
            };
            SetWindowLongPtrW(self.0, GWL_EXSTYLE, next as isize);
            let order = match z {
                1 => HWND_TOPMOST,
                -1 => HWND_BOTTOM,
                _ => HWND_NOTOPMOST,
            };
            SetWindowPos(
                self.0,
                order,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
    pub fn show(&self, visible: bool) {
        unsafe {
            ShowWindow(self.0, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }
}
pub fn track(h: HWND) {
    let mut t = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: h,
        dwHoverTime: 0,
    };
    unsafe {
        TrackMouseEvent(&mut t);
    }
}
pub fn cursor() -> POINT {
    unsafe {
        let mut p = zeroed();
        GetCursorPos(&mut p);
        p
    }
}
pub fn work_area(x: i32, y: i32, w: i32, h: i32) -> RECT {
    unsafe {
        let monitor = MonitorFromRect(
            &RECT {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            },
            MONITOR_DEFAULTTONEAREST,
        );
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..zeroed()
        };
        GetMonitorInfoW(monitor, &mut info);
        info.rcWork
    }
}
pub fn alert(h: HWND, s: &str) {
    unsafe {
        MessageBoxW(
            h,
            wide(s).as_ptr(),
            wide("RWidget").as_ptr(),
            MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND,
        );
    }
}
pub fn choose(h: HWND, folder: &Path) -> Option<PathBuf> {
    unsafe {
        let mut file = vec![0u16; 32768];
        let filter=wide("Skin Rainmeter (*.ini, *.rmskin)\0*.ini;*.rmskin\0Cấu hình (*.ini)\0*.ini\0Gói Rainmeter (*.rmskin)\0*.rmskin\0");
        let start = wide(&folder.to_string_lossy());
        let title = wide("Mở skin · RWidget");
        let mut dlg = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: h,
            lpstrFilter: filter.as_ptr(),
            lpstrFile: file.as_mut_ptr(),
            nMaxFile: file.len() as u32,
            lpstrInitialDir: start.as_ptr(),
            lpstrTitle: title.as_ptr(),
            Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
            ..zeroed()
        };
        if GetOpenFileNameW(&mut dlg) == 0 {
            return None;
        }
        let n = file.iter().position(|x| *x == 0)?;
        Some(PathBuf::from(OsString::from_wide(&file[..n])))
    }
}
pub fn edit(p: &Path) -> Result<(), String> {
    Command::new(system_dir().join("notepad.exe"))
        .arg(p)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}
pub fn folder(p: &Path) -> Result<(), String> {
    if !p.is_dir() {
        return Err("Không tìm thấy thư mục".into());
    }
    let status = unsafe {
        ShellExecuteW(
            null_mut(),
            wide("open").as_ptr(),
            wide(&p.to_string_lossy()).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if status as usize <= 32 {
        Err("Không mở được thư mục".into())
    } else {
        Ok(())
    }
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub fn startup() -> bool {
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(RUN_KEY).as_ptr(),
            wide("RWidget").as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            null_mut(),
        ) == 0
    }
}
pub fn toggle_startup() -> Result<(), String> {
    let key = wide(RUN_KEY);
    let name = wide("RWidget");
    let code = if startup() {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) }
    } else {
        let cmd = wide(&format!(
            "\"{}\"",
            std::env::current_exe()
                .map_err(|e| e.to_string())?
                .display()
        ));
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                cmd.as_ptr().cast(),
                (cmd.len() * 2) as u32,
            )
        }
    };
    if code != 0 {
        return Err(std::io::Error::from_raw_os_error(code as i32).to_string());
    }
    Ok(())
}

pub struct Tray(NOTIFYICONDATAW);
impl Tray {
    pub fn new(h: HWND) -> Self {
        let mut pixels = [0u32; 32 * 32];
        for (n, pixel) in pixels.iter_mut().enumerate() {
            let (x, y) = ((n % 32) as f32 - 15.5, (n / 32) as f32 - 15.5);
            let d = x.hypot(y);
            if d <= 15.5 {
                *pixel = if (9.0..=13.5).contains(&d) || d <= 4. {
                    0xff73ebc3
                } else {
                    0xff131720
                }
            }
        }
        unsafe {
            let icon = CreateIcon(
                GetModuleHandleW(null()),
                32,
                32,
                1,
                32,
                [0u8; 128].as_ptr(),
                pixels.as_ptr().cast(),
            );
            let mut data = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: h,
                uID: 1,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: TRAY,
                hIcon: icon,
                ..zeroed()
            };
            let tip = wide("RWidget · Quản lý skin");
            data.szTip[..tip.len()].copy_from_slice(&tip);
            Self(data)
        }
    }
    pub fn add(&self) -> bool {
        unsafe { Shell_NotifyIconW(NIM_ADD, &self.0) != 0 }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &self.0);
            DestroyIcon(self.0.hIcon);
        }
    }
}
pub struct Menu(pub HMENU);
impl Menu {
    pub fn new() -> Self {
        Self(unsafe { CreatePopupMenu() })
    }
    fn append(&self, flags: u32, id: usize, title: &str) {
        unsafe {
            AppendMenuW(self.0, flags, id, wide(&title.replace('&', "&&")).as_ptr());
        }
    }
    pub fn check(&self, id: usize, title: &str, on: bool) {
        self.append(if on { MF_CHECKED } else { MF_STRING }, id, title)
    }
    pub fn title(&self, title: &str) {
        self.append(MF_GRAYED, 0, title)
    }
    pub fn sep(&self) {
        self.append(MF_SEPARATOR, 0, "")
    }
    pub fn sub(&self, title: &str, child: Menu) {
        self.append(MF_POPUP, child.0 as usize, title);
        std::mem::forget(child)
    }
    pub fn popup(&self, h: HWND) -> usize {
        let p = cursor();
        unsafe {
            SetForegroundWindow(h);
            let id = TrackPopupMenu(
                self.0,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                p.x,
                p.y,
                0,
                h,
                null(),
            );
            PostMessageW(h, WM_NULL, 0, 0);
            id as usize
        }
    }
}
impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            DestroyMenu(self.0);
        }
    }
}
// Common controls keep a pointer to each tooltip's UTF-16 text for the tool's lifetime.
pub struct Tooltips {
    handle: Window,
    parent: HWND,
    items: Vec<([i32; 4], Vec<u16>)>,
}
impl Tooltips {
    pub fn new(parent: HWND) -> Self {
        use windows_sys::Win32::UI::Controls::*;
        unsafe {
            InitCommonControls();
            let h = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                TOOLTIPS_CLASSW,
                null(),
                WS_POPUP | TTS_ALWAYSTIP | TTS_NOPREFIX,
                0,
                0,
                0,
                0,
                parent,
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            if !h.is_null() {
                SendMessageW(h, TTM_SETMAXTIPWIDTH, 0, 350);
            }
            Self {
                handle: Window(h),
                parent,
                items: vec![],
            }
        }
    }
    pub fn sync(&mut self, items: Vec<([i32; 4], Vec<u16>)>) {
        use windows_sys::Win32::UI::Controls::*;
        if items == self.items || self.handle.0.is_null() {
            return;
        }
        unsafe {
            let mut tool = TTTOOLINFOW {
                cbSize: size_of::<TTTOOLINFOW>() as u32,
                uFlags: TTF_SUBCLASS,
                hwnd: self.parent,
                ..zeroed()
            };
            for n in 0..self.items.len() {
                tool.uId = n + 1;
                SendMessageW(self.handle.0, TTM_DELTOOLW, 0, &tool as *const _ as isize);
            }
            self.items = items;
            for (n, ([left, top, right, bottom], text)) in self.items.iter_mut().enumerate() {
                tool.uId = n + 1;
                tool.rect = RECT {
                    left: *left,
                    top: *top,
                    right: *right,
                    bottom: *bottom,
                };
                tool.lpszText = text.as_mut_ptr();
                SendMessageW(self.handle.0, TTM_ADDTOOLW, 0, &tool as *const _ as isize);
            }
        }
    }
}
/// Small native editor for an explicitly clicked numeric setting.
pub fn number_input(parent: HWND, value: &str) -> Option<String> {
    use windows_sys::Win32::UI::Controls::{EM_SETLIMITTEXT, EM_SETSEL};
    let point = cursor();
    let area = work_area(point.x, point.y, 1, 1);
    unsafe {
        let h = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_CLIENTEDGE,
            wide("EDIT").as_ptr(),
            wide(value).as_ptr(),
            WS_POPUP | WS_VISIBLE | ES_AUTOHSCROLL as u32,
            (point.x - 38).min(area.right - 120).max(area.left),
            (point.y - 12).min(area.bottom - 30).max(area.top),
            120,
            30,
            parent,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if h.is_null() {
            return None;
        }
        let _window = Window(h);
        SendMessageW(h, EM_SETLIMITTEXT, 16, 0);
        SendMessageW(h, EM_SETSEL, 0, -1);
        SetForegroundWindow(h);
        SetFocus(h);
        while GetFocus() == h {
            let mut msg = zeroed();
            if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
                PostQuitMessage(0);
                break;
            }
            if msg.hwnd == h && msg.message == WM_KEYDOWN {
                match msg.wParam as u16 {
                    VK_RETURN => {
                        let mut buf = [0; 24];
                        let count = GetWindowTextW(h, buf.as_mut_ptr(), 24);
                        return Some(
                            String::from_utf16_lossy(&buf[..count.max(0) as usize])
                                .trim()
                                .replace(',', "."),
                        );
                    }
                    VK_ESCAPE => break,
                    _ => {}
                }
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        None
    }
}
