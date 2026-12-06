use std::sync::mpsc;
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ToggleShowHide,
    ShowWindow,
    SwitchProfile(usize),
    ToggleSoundReactive,
    Quit,
}

pub struct TrayController {
    _tray: TrayIcon,
    action_rx: mpsc::Receiver<TrayAction>,
    active_profile: usize,
    sound_reactive: bool,
    #[cfg(windows)]
    popup: win_popup::DarkTrayPopup,
    #[cfg(not(windows))]
    menu: unix_menu::UnixTrayMenu,
}

impl TrayController {
    pub fn new() -> Result<Self, String> {
        let icon = load_tray_icon()?;
        #[cfg(not(windows))]
        let menu = unix_menu::UnixTrayMenu::new()?;

        let builder = TrayIconBuilder::new()
            .with_tooltip("OpenMouse")
            .with_icon(icon);
        #[cfg(not(windows))]
        let builder = builder.with_menu(Box::new(menu.root.clone()));

        let tray = builder.build().map_err(|e| e.to_string())?;

        let (action_tx, action_rx) = mpsc::channel();
        #[cfg(not(windows))]
        let _ = &action_tx;

        Ok(Self {
            _tray: tray,
            action_rx,
            active_profile: 0,
            sound_reactive: false,
            #[cfg(windows)]
            popup: win_popup::DarkTrayPopup::new(action_tx)?,
            #[cfg(not(windows))]
            menu,
        })
    }

    pub fn set_state(&mut self, active_profile: usize, sound_reactive: bool) {
        let next_prof = active_profile.min(3);
        #[cfg(not(windows))]
        if next_prof != self.active_profile || sound_reactive != self.sound_reactive {
            self.menu.sync_checks(next_prof, sound_reactive);
        }
        self.active_profile = next_prof;
        self.sound_reactive = sound_reactive;
    }

    pub fn poll_action(&mut self) -> Option<TrayAction> {
        if let Ok(act) = self.action_rx.try_recv() {
            return Some(act);
        }

        #[cfg(not(windows))]
        if let Some(act) = self.menu.poll_event() {
            return Some(act);
        }

        while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
            match ev {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } => return Some(TrayAction::ShowWindow),
                TrayIconEvent::Click {
                    button: MouseButton::Right,
                    button_state: MouseButtonState::Up,
                    ..
                } => {
                    #[cfg(windows)]
                    self.popup.show(self.active_profile, self.sound_reactive);
                }
                _ => {}
            }
        }
        None
    }
}

#[cfg(not(windows))]
mod unix_menu {
    use super::TrayAction;
    use tray_icon::menu::{
        CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem,
    };

    pub struct UnixTrayMenu {
        pub root: Menu,
        id_show: MenuId,
        profiles: [CheckMenuItem; 4],
        sound: CheckMenuItem,
        id_quit: MenuId,
    }

    impl UnixTrayMenu {
        pub fn new() -> Result<Self, String> {
            let root = Menu::new();
            let show = MenuItem::new("Show / Hide OpenMouse", true, None);
            let p0 = CheckMenuItem::new("Profile: Office", true, true, None);
            let p1 = CheckMenuItem::new("Profile: Game I", true, false, None);
            let p2 = CheckMenuItem::new("Profile: Game II", true, false, None);
            let p3 = CheckMenuItem::new("Profile: Game III", true, false, None);
            let sound = CheckMenuItem::new("Sound Reactive", true, false, None);
            let quit = MenuItem::new("Quit OpenMouse", true, None);

            root.append_items(&[
                &show,
                &PredefinedMenuItem::separator(),
                &p0,
                &p1,
                &p2,
                &p3,
                &PredefinedMenuItem::separator(),
                &sound,
                &PredefinedMenuItem::separator(),
                &quit,
            ])
            .map_err(|e| e.to_string())?;

            Ok(Self {
                root,
                id_show: show.id().clone(),
                profiles: [p0, p1, p2, p3],
                sound,
                id_quit: quit.id().clone(),
            })
        }

        pub fn sync_checks(&self, active_profile: usize, sound_reactive: bool) {
            for (i, item) in self.profiles.iter().enumerate() {
                item.set_checked(i == active_profile);
            }
            self.sound.set_checked(sound_reactive);
        }

        pub fn poll_event(&self) -> Option<TrayAction> {
            while let Ok(ev) = MenuEvent::receiver().try_recv() {
                if ev.id == self.id_show {
                    return Some(TrayAction::ToggleShowHide);
                }
                if ev.id == self.id_quit {
                    return Some(TrayAction::Quit);
                }
                if ev.id == *self.sound.id() {
                    return Some(TrayAction::ToggleSoundReactive);
                }
                for (i, item) in self.profiles.iter().enumerate() {
                    if ev.id == *item.id() {
                        return Some(TrayAction::SwitchProfile(i));
                    }
                }
            }
            None
        }
    }
}

#[cfg(windows)]
mod win_popup {
    use super::TrayAction;
    use std::cell::{Cell, RefCell};
    use std::f32::consts::TAU;
    use std::sync::{Once, mpsc};
    use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreatePen, CreateSolidBrush,
        DEFAULT_CHARSET, DT_LEFT, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, EndPaint,
        FF_SWISS, FW_MEDIUM, FillRect, FrameRect, GetMonitorInfoW, InvalidateRect, LineTo,
        MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MoveToEx, OUT_DEFAULT_PRECIS,
        PAINTSTRUCT, PS_SOLID, Polygon, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, GetWindowLongPtrW,
        HWND_TOPMOST, IDC_ARROW, LoadCursorW, RegisterClassW, SW_HIDE, SW_SHOW, SWP_SHOWWINDOW,
        SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, WA_INACTIVE, WM_ACTIVATE,
        WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WNDCLASSW,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    const VK_ESCAPE: WPARAM = 0x1B;

    const MENU_W: i32 = 212;
    const PAD_Y: i32 = 6;
    const ITEM_H: i32 = 30;
    const SEP_H: i32 = 9;

    #[derive(Clone, Copy)]
    enum Row {
        Action {
            label: &'static str,
            action: TrayAction,
            profile_idx: Option<usize>,
            is_sound: bool,
        },
        Sep,
    }

    const ROWS: &[Row] = &[
        Row::Action {
            label: "Show / Hide Window",
            action: TrayAction::ToggleShowHide,
            profile_idx: None,
            is_sound: false,
        },
        Row::Sep,
        Row::Action {
            label: "Profile 1: Office",
            action: TrayAction::SwitchProfile(0),
            profile_idx: Some(0),
            is_sound: false,
        },
        Row::Action {
            label: "Profile 2: Game I",
            action: TrayAction::SwitchProfile(1),
            profile_idx: Some(1),
            is_sound: false,
        },
        Row::Action {
            label: "Profile 3: Game II",
            action: TrayAction::SwitchProfile(2),
            profile_idx: Some(2),
            is_sound: false,
        },
        Row::Action {
            label: "Profile 4: Game III",
            action: TrayAction::SwitchProfile(3),
            profile_idx: Some(3),
            is_sound: false,
        },
        Row::Sep,
        Row::Action {
            label: "Sound Reactive",
            action: TrayAction::ToggleSoundReactive,
            profile_idx: None,
            is_sound: true,
        },
        Row::Sep,
        Row::Action {
            label: "Quit OpenMouse",
            action: TrayAction::Quit,
            profile_idx: None,
            is_sound: false,
        },
    ];

    struct PopupState {
        tx: mpsc::Sender<TrayAction>,
        active_profile: Cell<usize>,
        sound_reactive: Cell<bool>,
        hovered: Cell<Option<usize>>,
        row_rects: RefCell<Vec<RECT>>,
    }

    pub struct DarkTrayPopup {
        hwnd: HWND,
        state_ptr: *mut PopupState,
    }

    #[inline]
    const fn rgb_ref(r: u8, g: u8, b: u8) -> COLORREF {
        ((b as u32) << 16) | ((g as u32) << 8) | (r as u32)
    }

    fn wide_str(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn menu_height_and_rects() -> (i32, Vec<RECT>) {
        let mut y = PAD_Y;
        let mut rects = Vec::with_capacity(ROWS.len());
        for row in ROWS {
            match row {
                Row::Action { .. } => {
                    rects.push(RECT {
                        left: 4,
                        top: y,
                        right: MENU_W - 4,
                        bottom: y + ITEM_H,
                    });
                    y += ITEM_H;
                }
                Row::Sep => {
                    rects.push(RECT {
                        left: 10,
                        top: y,
                        right: MENU_W - 10,
                        bottom: y + SEP_H,
                    });
                    y += SEP_H;
                }
            }
        }
        (y + PAD_Y, rects)
    }

    static REG_CLASS: Once = Once::new();

    impl DarkTrayPopup {
        pub fn new(tx: mpsc::Sender<TrayAction>) -> Result<Self, String> {
            let class_name = wide_str("OpenMouseDarkTrayMenu");
            unsafe {
                let hinst = GetModuleHandleW(std::ptr::null());
                REG_CLASS.call_once(|| {
                    let wc = WNDCLASSW {
                        style: 0,
                        lpfnWndProc: Some(wnd_proc),
                        cbClsExtra: 0,
                        cbWndExtra: 0,
                        hInstance: hinst,
                        hIcon: std::ptr::null_mut(),
                        hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                        hbrBackground: std::ptr::null_mut(),
                        lpszMenuName: std::ptr::null(),
                        lpszClassName: class_name.as_ptr(),
                    };
                    RegisterClassW(&wc);
                });

                let (menu_h, rects) = menu_height_and_rects();
                let state = Box::new(PopupState {
                    tx,
                    active_profile: Cell::new(0),
                    sound_reactive: Cell::new(false),
                    hovered: Cell::new(None),
                    row_rects: RefCell::new(rects),
                });
                let state_ptr = Box::into_raw(state);

                let hwnd = CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                    class_name.as_ptr(),
                    std::ptr::null(),
                    WS_POPUP,
                    0,
                    0,
                    MENU_W,
                    menu_h,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    hinst,
                    std::ptr::null(),
                );
                if hwnd.is_null() {
                    drop(Box::from_raw(state_ptr));
                    return Err("Failed to create dark tray popup window".into());
                }
                SetWindowLongPtrW(hwnd, (-21) as i32 /* GWLP_USERDATA */, state_ptr as isize);
                Ok(Self { hwnd, state_ptr })
            }
        }

        pub fn show(&mut self, active_profile: usize, sound_reactive: bool) {
            unsafe {
                let state = &*self.state_ptr;
                state.active_profile.set(active_profile.min(3));
                state.sound_reactive.set(sound_reactive);
                state.hovered.set(None);

                let (menu_h, _) = menu_height_and_rects();
                let mut pt = POINT { x: 0, y: 0 };
                GetCursorPos(&mut pt);

                let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
                let mut mi: MONITORINFO = std::mem::zeroed();
                mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                let (mut x, mut y) = (pt.x, pt.y - menu_h);
                if GetMonitorInfoW(hmon, &mut mi) != 0 {
                    let wa = mi.rcWork;
                    if x + MENU_W > wa.right {
                        x = wa.right - MENU_W - 6;
                    }
                    if x < wa.left {
                        x = wa.left + 6;
                    }
                    if y < wa.top {
                        y = pt.y + 6;
                    }
                    if y + menu_h > wa.bottom {
                        y = wa.bottom - menu_h - 6;
                    }
                }

                SetForegroundWindow(self.hwnd);
                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    x,
                    y,
                    MENU_W,
                    menu_h,
                    SWP_SHOWWINDOW,
                );
                ShowWindow(self.hwnd, SW_SHOW);
                InvalidateRect(self.hwnd, std::ptr::null(), 0);
            }
        }
    }

    impl Drop for DarkTrayPopup {
        fn drop(&mut self) {
            unsafe {
                if !self.hwnd.is_null() {
                    SetWindowLongPtrW(self.hwnd, (-21) as i32, 0);
                    DestroyWindow(self.hwnd);
                }
                if !self.state_ptr.is_null() {
                    drop(Box::from_raw(self.state_ptr));
                }
            }
        }
    }

    unsafe fn paint_hex(hdc: *mut std::ffi::c_void, cx: i32, cy: i32, r: f32, fill: Option<COLORREF>, stroke: COLORREF) {
        unsafe {
            let mut pts = [POINT { x: 0, y: 0 }; 6];
            for (i, pt) in pts.iter_mut().enumerate() {
                let a = (TAU / 6.0) * i as f32 + (TAU / 12.0);
                pt.x = cx + (r * a.cos()).round() as i32;
                pt.y = cy + (r * a.sin()).round() as i32;
            }
            let brush = if let Some(col) = fill {
                CreateSolidBrush(col)
            } else {
                CreateSolidBrush(rgb_ref(0x12, 0x12, 0x15))
            };
            let pen = CreatePen(PS_SOLID as i32, 1, stroke);
            let old_b = SelectObject(hdc, brush);
            let old_p = SelectObject(hdc, pen);
            Polygon(hdc, pts.as_ptr(), 6);
            SelectObject(hdc, old_b);
            SelectObject(hdc, old_p);
            DeleteObject(brush);
            DeleteObject(pen);
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            let ptr = GetWindowLongPtrW(hwnd, (-21) as i32) as *mut PopupState;
            match msg {
                WM_ERASEBKGND => 1,
                WM_ACTIVATE => {
                    if (wparam & 0xFFFF) == WA_INACTIVE as usize {
                        ShowWindow(hwnd, SW_HIDE);
                    }
                    0
                }
                WM_KEYDOWN => {
                    if wparam == VK_ESCAPE {
                        ShowWindow(hwnd, SW_HIDE);
                    }
                    0
                }
                WM_MOUSEMOVE => {
                    if !ptr.is_null() {
                        let st = &*ptr;
                        let mx = (lparam & 0xFFFF) as i16 as i32;
                        let my = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                        let rects = st.row_rects.borrow();
                        let mut hit = None;
                        for (i, (row, r)) in ROWS.iter().zip(rects.iter()).enumerate() {
                            if let Row::Action { .. } = row
                                && mx >= r.left
                                && mx <= r.right
                                && my >= r.top
                                && my <= r.bottom
                            {
                                hit = Some(i);
                                break;
                            }
                        }
                        if st.hovered.get() != hit {
                            st.hovered.set(hit);
                            InvalidateRect(hwnd, std::ptr::null(), 0);
                        }
                    }
                    0
                }
                WM_LBUTTONUP => {
                    if !ptr.is_null() {
                        let st = &*ptr;
                        let mx = (lparam & 0xFFFF) as i16 as i32;
                        let my = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                        let rects = st.row_rects.borrow();
                        for (row, r) in ROWS.iter().zip(rects.iter()) {
                            if let Row::Action { action, .. } = row
                                && mx >= r.left
                                && mx <= r.right
                                && my >= r.top
                                && my <= r.bottom
                            {
                                let _ = st.tx.send(*action);
                                break;
                            }
                        }
                    }
                    ShowWindow(hwnd, SW_HIDE);
                    0
                }
                WM_PAINT => {
                    let mut ps: PAINTSTRUCT = std::mem::zeroed();
                    let hdc = BeginPaint(hwnd, &mut ps);
                    if !ptr.is_null() {
                        let st = &*ptr;
                        let (menu_h, _) = menu_height_and_rects();
                        let full = RECT {
                            left: 0,
                            top: 0,
                            right: MENU_W,
                            bottom: menu_h,
                        };
                        let bg_br = CreateSolidBrush(rgb_ref(0x0A, 0x0A, 0x0C));
                        FillRect(hdc, &full, bg_br);
                        DeleteObject(bg_br);

                        let border_br = CreateSolidBrush(rgb_ref(0x2E, 0x2E, 0x35));
                        FrameRect(hdc, &full, border_br);
                        DeleteObject(border_br);

                        let font_name = wide_str("Segoe UI");
                        let hfont = CreateFontW(
                            -14,
                            0,
                            0,
                            0,
                            FW_MEDIUM as i32,
                            0,
                            0,
                            0,
                            DEFAULT_CHARSET as u32,
                            OUT_DEFAULT_PRECIS as u32,
                            CLIP_DEFAULT_PRECIS as u32,
                            CLEARTYPE_QUALITY as u32,
                            FF_SWISS as u32,
                            font_name.as_ptr(),
                        );
                        let old_font = SelectObject(hdc, hfont);
                        SetBkMode(hdc, TRANSPARENT as i32);

                        let hov = st.hovered.get();
                        let active_p = st.active_profile.get();
                        let sound_on = st.sound_reactive.get();
                        let rects = st.row_rects.borrow();

                        for (i, (row, r)) in ROWS.iter().zip(rects.iter()).enumerate() {
                            match *row {
                                Row::Sep => {
                                    let sep_y = (r.top + r.bottom) / 2;
                                    let pen = CreatePen(PS_SOLID as i32, 1, rgb_ref(0x24, 0x24, 0x2A));
                                    let old_p = SelectObject(hdc, pen);
                                    MoveToEx(hdc, r.left, sep_y, std::ptr::null_mut());
                                    LineTo(hdc, r.right, sep_y);
                                    SelectObject(hdc, old_p);
                                    DeleteObject(pen);
                                }
                                Row::Action {
                                    label,
                                    profile_idx,
                                    is_sound,
                                    ..
                                } => {
                                    let is_hov = hov == Some(i);
                                    if is_hov {
                                        let h_br = CreateSolidBrush(rgb_ref(0x1A, 0x1A, 0x1E));
                                        FillRect(hdc, r, h_br);
                                        DeleteObject(h_br);
                                        let h_bdr = CreateSolidBrush(rgb_ref(0xFF, 0xFF, 0xFF));
                                        FrameRect(hdc, r, h_bdr);
                                        DeleteObject(h_bdr);
                                    }

                                    let checked = profile_idx == Some(active_p) || (is_sound && sound_on);
                                    if profile_idx.is_some() || is_sound {
                                        let cy = (r.top + r.bottom) / 2;
                                        let cx = r.left + 15;
                                        let red = rgb_ref(0xFF, 0x45, 0x52);
                                        if checked {
                                            paint_hex(hdc, cx, cy, 5.5, Some(red), red);
                                        } else {
                                            paint_hex(hdc, cx, cy, 5.5, None, rgb_ref(0x3C, 0x3C, 0x46));
                                        }
                                    }

                                    let txt_col = if is_hov {
                                        rgb_ref(0xFF, 0xFF, 0xFF)
                                    } else if checked {
                                        rgb_ref(0xEC, 0xEC, 0xF0)
                                    } else {
                                        rgb_ref(0xB4, 0xB4, 0xBE)
                                    };
                                    SetTextColor(hdc, txt_col);

                                    let mut tr = RECT {
                                        left: r.left + if profile_idx.is_some() || is_sound { 28 } else { 12 },
                                        top: r.top,
                                        right: r.right - 8,
                                        bottom: r.bottom,
                                    };
                                    let mut wtxt = wide_str(label);
                                    DrawTextW(
                                        hdc,
                                        wtxt.as_mut_ptr(),
                                        (wtxt.len() - 1) as i32,
                                        &mut tr,
                                        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                                    );
                                }
                            }
                        }

                        SelectObject(hdc, old_font);
                        DeleteObject(hfont);
                    }
                    EndPaint(hwnd, &ps);
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
    }
}

pub fn load_app_icon_rgba() -> Result<(Vec<u8>, u32, u32), String> {
    let bytes: &[u8] = include_bytes!("../assets/icon.png");
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let buf_size = reader
        .output_buffer_size()
        .ok_or_else(|| "Unknown PNG output buffer size".to_string())?;
    let mut buf = vec![0u8; buf_size];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
        png::ColorType::Rgb => {
            let src = &buf[..info.buffer_size()];
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in src.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        other => return Err(format!("Unsupported PNG color type: {other:?}")),
    };
    Ok((rgba, info.width, info.height))
}

fn load_tray_icon() -> Result<Icon, String> {
    let (rgba, w, h) = load_app_icon_rgba()?;
    Icon::from_rgba(rgba, w, h).map_err(|e| e.to_string())
}
