mod data;
mod model;
mod paint;

use crate::{
    apps, controls, dock,
    geometry::Area,
    render::{Panel, Renderer},
};
use data::{Kind, Reply, Request, TABS};
use model::{Input, VISIBLE, selection};
use std::sync::mpsc::{Receiver, Sender};
use windows::{
    ApplicationModel::DataTransfer::{Clipboard, SetHistoryItemAsContentStatus},
    Win32::{
        Foundation::*,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::Result,
};

pub const TOGGLE: u32 = WM_APP + 8;
pub const HOTKEY: i32 = 4;
const LEFT: [f32; 6] = [36., 103., 253., 345., 485., 632.];
const ROW: f32 = 52.;
const TOP: f32 = 138.;

pub fn register(hwnd: HWND) -> bool {
    unsafe {
        RegisterHotKey(
            Some(hwnd),
            HOTKEY,
            MOD_ALT | MOD_NOREPEAT,
            VK_SPACE.0 as u32,
        )
        .is_ok()
    }
}

pub struct Search {
    hwnd: HWND,
    scale: f32,
    hotkey: bool,
    pub dirty: std::cell::Cell<bool>,
    pub last_input: std::time::Instant,
    pub icons: Vec<Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap>>,
    tab: usize,
    input: Input,
    high: Option<u16>,
    selected: usize,
    first: usize,
    tx: Sender<Request>,
    rx: Receiver<Reply>,
    id: u64,
    reply: Option<Reply>,
}

impl Drop for Search {
    fn drop(&mut self) {
        println!("Search closed");
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }
}

impl Search {
    pub fn open(hwnd: HWND, renderer: &Renderer, hotkey: bool) -> Result<Renderer> {
        unsafe {
            let w = GetSystemMetrics(SM_CXSCREEN);
            let h = GetSystemMetrics(SM_CYSCREEN);
            let scale = dock::scale(w, h)
                .max(0.85)
                .min(w as f32 / 680.)
                .min(h as f32 / 680.);
            let width = (668. * scale).round() as i32;
            let height = (510. * scale).round() as i32;
            let area = Area {
                x: (w - width) / 2,
                y: (h - height) * 2 / 5,
                w: width,
                h: height,
            };
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                area.x,
                area.y,
                width,
                height,
                SWP_NOACTIVATE,
            )?;
            let pinned = renderer
                .dock
                .iter()
                .flat_map(dock::Dock::pinned)
                .take(3)
                .map(|app| data::Item::new(Kind::App, app.name().into(), app.launch.clone()))
                .collect();
            let (tx, rx) = data::start(hwnd, pinned)?;
            let mut search = Self {
                hwnd,
                scale,
                hotkey,
                dirty: std::cell::Cell::new(true),
                last_input: std::time::Instant::now(),
                icons: vec![],
                tab: 0,
                input: Input::default(),
                high: None,
                selected: 0,
                first: 0,
                tx,
                rx,
                id: 0,
                reply: None,
            };
            search.query(false);
            renderer.popup(hwnd, area, scale, Panel::Search(search))
        }
    }

    pub fn snapshot_ready(&self) -> bool {
        self.reply.is_some() && self.tab == 0 && self.input.text.is_empty()
    }

    fn query(&mut self, paste: bool) {
        self.id += 1;
        self.selected = 0;
        self.first = 0;
        self.reply = None;
        let req = Request {
            id: self.id,
            kind: TABS[self.tab].0,
            query: self.input.text.clone(),
            paste,
        };
        if self.tx.send(req).is_err() {
            self.failed(crate::locale::tr("Поиск недоступен"));
        }
    }

    fn failed(&mut self, hint: &'static str) {
        self.reply = Some(Reply {
            id: self.id,
            items: vec![],
            hint,
            paste: None,
        });
    }

    fn close(&self) -> Result<()> {
        unsafe { PostMessageW(Some(self.hwnd), controls::CLOSE, WPARAM(0), LPARAM(0)) }
    }

    fn activate(&mut self) -> Result<()> {
        let Some(item) = self.reply.as_ref().and_then(|r| r.items.get(self.selected)) else {
            return Ok(());
        };
        let ok = if item.kind == Kind::Clip {
            item.clip.as_ref().is_none_or(|c| {
                Clipboard::SetHistoryItemAsContent(c) == Ok(SetHistoryItemAsContentStatus::Success)
            })
        } else {
            apps::open(&item.target).is_ok()
        };
        if ok {
            self.close()?;
        } else {
            self.failed(crate::locale::tr("Не удалось открыть результат"));
        }
        Ok(())
    }

    fn navigate(&mut self, delta: i32) {
        let count = self.reply.as_ref().map_or(0, |r| r.items.len());
        (self.selected, self.first) = selection(self.selected, self.first, delta, count);
    }

    pub fn message(&mut self, msg: &MSG) -> Result<bool> {
        let key = VIRTUAL_KEY(msg.wParam.0 as u16);
        match msg.message {
            data::UPDATED => {
                let Some(reply) = self.rx.try_iter().last().filter(|r| r.id == self.id) else {
                    return Ok(false);
                };
                if let Some(txt) = reply.paste {
                    self.input.insert(&txt);
                    self.query(false);
                } else {
                    if self.id == 1 {
                        println!("Search ready: {}", reply.items.len());
                    }
                    self.reply = Some(reply);
                }
            }
            WM_KEYDOWN => {
                let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                match key {
                    VK_ESCAPE => self.close()?,
                    VK_RETURN => self.activate()?,
                    VK_UP => self.navigate(-1),
                    VK_DOWN => self.navigate(1),
                    VK_TAB => {
                        let back = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                        self.tab = (self.tab + if back { TABS.len() - 1 } else { 1 }) % TABS.len();
                        self.query(false);
                    }
                    VK_A if ctrl => self.input.select_all = true,
                    VK_V if ctrl => self.query(true),
                    VK_BACK | VK_DELETE => {
                        if key == VK_BACK || self.input.select_all {
                            self.input.backspace();
                        } else if self.input.caret < self.input.text.len() {
                            self.input.text.remove(self.input.caret);
                        }
                        self.query(false);
                    }
                    VK_LEFT | VK_RIGHT | VK_HOME | VK_END => {
                        if key == VK_HOME || key == VK_LEFT && self.input.select_all {
                            self.input.caret = 0;
                        } else if key == VK_END || self.input.select_all {
                            self.input.caret = self.input.text.len();
                        } else if key == VK_LEFT {
                            self.input.left();
                        } else {
                            self.input.right();
                        }
                        self.input.select_all = false;
                    }
                    _ => {
                        unsafe {
                            let _ = TranslateMessage(msg);
                        }
                        return Ok(false);
                    }
                }
            }
            WM_CHAR => {
                let code = msg.wParam.0 as u16;
                if code < 32 || code == 127 {
                    return Ok(false);
                }
                if (0xd800..=0xdbff).contains(&code) {
                    self.high = Some(code);
                    return Ok(false);
                }
                let units = [self.high.take().unwrap_or_default(), code];
                let txt =
                    String::from_utf16_lossy(if units[0] == 0 { &units[1..] } else { &units });
                self.input.insert(&txt);
                self.query(false);
            }
            WM_MOUSEWHEEL => self.navigate(-((msg.wParam.0 >> 16) as i16 as i32).signum()),
            WM_LBUTTONUP => {
                let x = msg.lParam.0 as i16 as f32 / self.scale;
                let y = (msg.lParam.0 >> 16) as i16 as f32 / self.scale;
                if (83.0..121.).contains(&y)
                    && let Some(tab) = LEFT.windows(2).position(|r| (r[0]..r[1]).contains(&x))
                {
                    self.tab = tab;
                    self.query(false);
                } else if (TOP..TOP + VISIBLE as f32 * ROW).contains(&y)
                    && (28.0..640.).contains(&x)
                {
                    let index = self.first + ((y - TOP) / ROW) as usize;
                    if self.reply.as_ref().is_some_and(|r| index < r.items.len()) {
                        self.selected = index;
                        self.activate()?;
                    }
                } else if y < 83. && x > 581. {
                    if self.input.text.is_empty() {
                        self.close()?;
                    } else {
                        self.input = Input::default();
                        self.query(false);
                    }
                } else if y < 83. {
                    self.input.select_all = false;
                    self.input.caret = self.input.text.len();
                } else {
                    return Ok(false);
                }
            }
            _ => {
                unsafe {
                    DispatchMessageW(msg);
                }
                return Ok(false);
            }
        }
        self.last_input = std::time::Instant::now();
        self.dirty.set(true);
        Ok(true)
    }
}
