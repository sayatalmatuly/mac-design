use crate::{dock::fill, geometry::Area, render::Gpu};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dwm::*,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{BOOL, Error, Result, w},
};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    System,
    App,
    Dock,
}

fn step(ids: &[usize], current: Option<usize>, up: bool) -> Option<usize> {
    let n = ids.len();
    (0..n)
        .map(|offset| {
            if up {
                (current.unwrap_or(0) + n - 1 - offset) % n
            } else {
                (current.map_or(0, |i| i + 1) + offset) % n
            }
        })
        .find(|&i| ids[i] != 0)
}

fn glyph(kind: Kind, id: usize) -> &'static str {
    match (kind, id) {
        (Kind::System, 11) => "\u{e7f4}",
        (Kind::System, 10) => "\u{e713}",
        (Kind::System, 12) => "\u{e719}",
        (Kind::System, 1) => "\u{e7f8}",
        (Kind::System, 13) => "\u{e81c}",
        (Kind::System, 14) => "\u{e9d9}",
        (Kind::System, 15) => "\u{e7e8}",
        (Kind::System, 16) => "\u{e72e}",
        (Kind::System, 2) | (Kind::Dock, 6) => "\u{e8bb}",
        (Kind::Dock, 1) => "\u{e8a7}",
        (Kind::Dock, 2) => "\u{e718}",
        (Kind::Dock, 7) => "\u{e896}",
        (Kind::Dock, 3) => "\u{e74d}",
        (Kind::Dock, 4) => "\u{e7f4}",
        (Kind::Dock, 5) => "\u{e790}",
        (Kind::Dock, 10..) => "\u{e8a5}",
        _ => "",
    }
}

unsafe extern "system" fn window(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

pub fn track(
    gpu: &Gpu,
    owner: HWND,
    menu: HMENU,
    anchor: POINT,
    scale: f32,
    kind: Kind,
) -> Result<usize> {
    unsafe {
        let mut ids = Vec::new();
        let mut rows = Vec::new();
        let mut y = 6.;
        let width = if kind == Kind::Dock { 304. } else { 260. };
        for i in 0..GetMenuItemCount(Some(menu)) {
            let flags = GetMenuState(menu, i as u32, MF_BYPOSITION);
            let mut buf = [0; 512];
            let n = GetMenuStringW(menu, i as u32, Some(&mut buf), MF_BYPOSITION);
            let id = if flags & (MF_GRAYED | MF_DISABLED | MF_SEPARATOR).0 == 0 {
                GetMenuItemID(menu, i) as usize
            } else {
                0
            };
            let sep = flags & MF_SEPARATOR.0 != 0;
            let label = String::from_utf16_lossy(&buf[..n.max(0) as usize]).replace("&&", "&");
            let icon = if flags & MF_CHECKED.0 != 0 {
                "\u{e73e}"
            } else {
                glyph(kind, id)
            };
            rows.push((y, sep, label, icon));
            ids.push(id);
            y += if sep { 9. } else { 29. };
        }
        let h = ((y + 6.) * scale).ceil() as i32;
        let w = (width * scale).ceil() as i32;
        let screen_h = GetSystemMetrics(SM_CYSCREEN);
        let mut reader = BOOL(0);
        let _ = SystemParametersInfoW(
            SPI_GETSCREENREADER,
            0,
            Some((&mut reader as *mut BOOL).cast()),
            Default::default(),
        );
        if reader.as_bool() || h > screen_h - 40 {
            let align = if kind == Kind::Dock {
                TPM_BOTTOMALIGN
            } else {
                TPM_TOPALIGN
            };
            return Ok(TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | align,
                anchor.x,
                anchor.y,
                None,
                owner,
                None,
            )
            .0 as usize);
        }
        let x = if kind == Kind::Dock {
            anchor.x - w / 2
        } else {
            anchor.x
        };
        let y = if kind == Kind::Dock {
            anchor.y - h - 3
        } else {
            anchor.y + 3
        };
        let area = Area {
            x: x.clamp(2, (GetSystemMetrics(SM_CXSCREEN) - w - 2).max(2)),
            y: y.clamp(2, screen_h - h - 2),
            w,
            h,
        };
        let class = w!("glasshell.Flyout");
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        if RegisterClassW(&WNDCLASSW {
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(window),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: class,
            ..Default::default()
        }) == 0
            && GetLastError() != ERROR_CLASS_ALREADY_EXISTS
        {
            return Err(Error::from_thread());
        }
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            class,
            class,
            WS_POPUP,
            area.x,
            area.y,
            w,
            h,
            Some(owner),
            None,
            Some(instance),
            None,
        )?;
        let result = (|| -> Result<usize> {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&DWMWCP_ROUND as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
                4,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                (&DWMSBT_TRANSIENTWINDOW as *const DWM_SYSTEMBACKDROP_TYPE).cast(),
                4,
            );
            let surface = gpu.panel(hwnd, area, scale)?;
            let rt = &surface.text;
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let font = |family| {
                let f = factory.CreateTextFormat(
                    family,
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    13.5,
                    w!("ru-RU"),
                )?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                Ok::<_, Error>(f)
            };
            let label = font(w!("Segoe UI Variable"))?;
            let icon = font(w!("Segoe Fluent Icons"))?;
            let ink = fill(rt, 0x151c24, 1.)?;
            let white = fill(rt, 0xffffff, 1.)?;
            let dim = fill(rt, 0x526375, 0.86)?;
            let face = fill(rt, 0xe0f2ff, 0.74)?;
            let line = fill(rt, 0x465569, 0.20)?;
            let active = fill(rt, 0x0875ea, 0.95)?;
            let paint = |selected: Option<usize>| -> Result<()> {
                let pill = |x, y, w, h, r, b: &ID2D1SolidColorBrush| {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: x,
                                top: y,
                                right: x + w,
                                bottom: y + h,
                            },
                            radiusX: r,
                            radiusY: r,
                        },
                        b,
                    )
                };
                rt.BeginDraw();
                rt.Clear(None);
                pill(0., 0., width, h as f32 / scale, 12., &face);
                pill(12., 0., width - 24., 0.8, 0., &white);
                for (i, &(top, sep, ref title, symbol)) in rows.iter().enumerate() {
                    if sep {
                        pill(12., top + 4., width - 24., 0.8, 0., &line);
                        continue;
                    }
                    let brush = if ids[i] == 0 {
                        &dim
                    } else if selected == Some(i) {
                        pill(5., top, width - 10., 29., 7., &active);
                        &white
                    } else {
                        &ink
                    };
                    for (text, left, f) in [(symbol, 14., &icon), (title.as_str(), 36., &label)] {
                        rt.DrawText(
                            &text.encode_utf16().collect::<Vec<_>>(),
                            f,
                            &D2D_RECT_F {
                                left,
                                top,
                                right: width - 11.,
                                bottom: top + 29.,
                            },
                            brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
                rt.EndDraw(None, None)?;
                surface.present()
            };
            let mut selected = None;
            paint(None)?;
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
            let _ = SetCapture(hwnd);
            // Windows may leave focus with the previous app after a non-activating click.
            let focus = GetForegroundWindow();
            let mut msg = MSG::default();
            loop {
                match GetMessageW(&mut msg, None, 0, 0).0 {
                    -1 => return Err(Error::from_thread()),
                    0 => {
                        PostQuitMessage(msg.wParam.0 as i32);
                        break;
                    }
                    _ => {}
                }
                if GetCapture() != hwnd || GetForegroundWindow() != focus {
                    break;
                }
                if msg.hwnd != hwnd {
                    if msg.message == WM_TIMER && !crate::taskbar::watching()? {
                        break;
                    }
                    if msg.message == WM_HOTKEY
                        || matches!(
                            msg.message,
                            crate::settings::OPEN
                                | crate::controls::TOGGLE
                                | crate::search::TOGGLE
                                | crate::menubar::REPOSITION
                                | crate::menubar::REREGISTER
                        )
                        || msg.message == WM_APP + 1
                    {
                        PostMessageW(Some(msg.hwnd), msg.message, msg.wParam, msg.lParam)?;
                        break;
                    }
                    DispatchMessageW(&msg);
                    continue;
                }
                let next = match msg.message {
                    WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_LBUTTONUP
                    | WM_RBUTTONUP => {
                        let x = (msg.lParam.0 as i16) as f32 / scale;
                        let y = ((msg.lParam.0 >> 16) as i16) as f32 / scale;
                        let inside =
                            (0. ..width).contains(&x) && (0. ..h as f32 / scale).contains(&y);
                        if !inside && msg.message != WM_MOUSEMOVE {
                            break;
                        }
                        let hit = rows.iter().enumerate().position(|(i, row)| {
                            inside && ids[i] != 0 && (row.0..row.0 + 29.).contains(&y)
                        });
                        if matches!(msg.message, WM_LBUTTONUP | WM_RBUTTONUP)
                            && let Some(i) = hit
                        {
                            return Ok(ids[i]);
                        }
                        hit
                    }
                    WM_KEYDOWN => match VIRTUAL_KEY(msg.wParam.0 as u16) {
                        VK_ESCAPE => break,
                        VK_UP | VK_DOWN => step(&ids, selected, msg.wParam.0 == VK_UP.0 as usize),
                        VK_RETURN | VK_SPACE => return Ok(selected.map_or(0, |i| ids[i])),
                        _ => continue,
                    },
                    WM_CLOSE | WM_SYSKEYDOWN => break,
                    _ => {
                        DispatchMessageW(&msg);
                        continue;
                    }
                };
                if selected != next {
                    selected = next;
                    paint(selected)?;
                }
            }
            Ok(0)
        })();
        if GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
        if GetForegroundWindow() == hwnd {
            let _ = SetForegroundWindow(owner);
        }
        let _ = DestroyWindow(hwnd);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_skips_disabled_items_and_wraps() {
        let ids = [0, 11, 0, 14, 0];
        assert_eq!(step(&ids, None, false), Some(1));
        assert_eq!(step(&ids, Some(1), true), Some(3));
        assert_eq!(step(&ids, Some(3), false), Some(1));
        assert_eq!(step(&[0], None, true), None);
        assert_eq!(step(&[], None, false), None);
    }
}
