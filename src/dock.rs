pub fn scale(width: i32, height: i32) -> f32 {
    (width as f32 / 1920.).min(height as f32 / 1080.)
}

fn slot_width(count: usize, width: f32) -> f32 {
    ((width - 68.) / (count + 2) as f32).min(67.)
}
fn hit(x: f32, count: usize, slot: f32) -> Option<usize> {
    let end = 20. + count as f32 * slot;
    if (20. ..end).contains(&x) {
        Some(((x - 20.) / slot) as usize)
    } else if (x - (end + 26. + slot * 0.5)).abs() <= slot * 0.4 {
        Some(count)
    } else if (x - (end + 26. + slot * 1.5)).abs() <= slot * 0.4 {
        Some(count + 1)
    } else {
        None
    }
}

use crate::{
    apps::{self, App, TRASH},
    geometry::Area,
};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Dwm::*,
            Gdi::*,
        },
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{Error, HSTRING, Result},
};

#[derive(Debug, PartialEq)]
enum Action {
    Launch,
    Minimize,
    Restore,
    Focus,
}

fn action(window: Option<(bool, bool)>) -> Action {
    match window {
        None => Action::Launch,
        Some((_, true)) => Action::Restore,
        Some((true, false)) => Action::Minimize,
        Some((false, false)) => Action::Focus,
    }
}

fn lift(t: f32) -> f32 {
    let (phase, height) = if t < 0.32 {
        (t / 0.32, 22.)
    } else {
        ((t - 0.32) / 0.18, 6.)
    };
    height * 4. * phase * (1. - phase).max(0.)
}

const DOWNLOADS: &str = "shell:Downloads";
pub const BOUNCE: usize = 2;

pub struct Dock {
    apps: Vec<App>,
    trash: Option<ID2D1Bitmap>,
    downloads: Option<ID2D1Bitmap>,
    file: PathBuf,
    slot: f32,
    pub scale: f32,
    hover: Option<f32>,
    preview: Option<Preview>,
    pressed: Option<usize>,
    bounce: Option<(usize, Instant)>,
    pub auto_hide: bool,
    pub area: Area,
}

pub(crate) fn fill(rt: &ID2D1RenderTarget, color: u32, a: f32) -> Result<ID2D1SolidColorBrush> {
    let rgb = |s: u32| ((color >> s) & 255) as f32 / 255.;
    unsafe {
        rt.CreateSolidColorBrush(
            &D2D1_COLOR_F {
                r: rgb(16),
                g: rgb(8),
                b: rgb(0),
                a,
            },
            None,
        )
    }
}

impl Dock {
    pub fn new(width: i32, height: i32) -> Result<Self> {
        let file = PathBuf::from(
            std::env::var_os("LOCALAPPDATA")
                .ok_or_else(|| Error::new(E_FAIL, "Missing LOCALAPPDATA"))?,
        )
        .join("glasshell")
        .join("dock.txt");
        let mut apps = vec![];
        let mut auto_hide = false;
        match fs::read_to_string(&file) {
            Ok(text) => {
                for line in text.lines() {
                    if line == "autohide" {
                        auto_hide = true;
                        continue;
                    }
                    if let Some((path, launch)) = line.split_once('\t')
                        && Path::new(path).is_absolute()
                        && path.to_ascii_lowercase().ends_with(".exe")
                        && (path == launch || launch.starts_with("shell:AppsFolder\\"))
                        && !apps.iter().any(|a: &App| a.launch == launch)
                    {
                        apps.push(App::new(path.to_owned(), launch.to_owned(), true));
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => apps = apps::initial_pins(),
            Err(e) => return Err(e.into()),
        }
        let scale = scale(width, height);
        let mut dock = Self {
            apps,
            file,
            auto_hide,
            trash: None,
            downloads: None,
            slot: 0.,
            scale,
            pressed: None,
            bounce: None,
            hover: None,
            preview: None,
            area: Area {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            },
        };
        dock.sync()?;
        dock.layout(width, height);
        Ok(dock)
    }

    pub fn layout(&mut self, width: i32, height: i32) {
        self.preview = None;
        self.bounce = None;
        self.hover = None;
        self.apps.retain(|a| a.pinned || !a.windows.is_empty());
        self.apps.sort_by_key(|a| !a.pinned);
        self.slot = slot_width(self.apps.len(), width as f32 / self.scale);
        let w = ((66. + (self.apps.len() + 2) as f32 * self.slot) * self.scale).round() as i32;
        let h = (124. * self.scale).round() as i32;
        self.area = Area {
            x: (width - w) / 2,
            y: height - h,
            w,
            h,
        };
    }

    pub fn save(&self) -> Result<()> {
        let mut text = String::from(if self.auto_hide { "autohide\n" } else { "" });
        for app in self.apps.iter().filter(|a| a.pinned) {
            text.push_str(&format!("{}\t{}\n", app.path, app.launch));
        }
        fs::create_dir_all(self.file.parent().unwrap())?;
        let tmp = self.file.with_extension("tmp");
        fs::write(&tmp, text)?;
        fs::rename(tmp, &self.file)?;
        Ok(())
    }

    pub fn busy(&self) -> bool {
        self.pressed.is_some() || self.bounce.is_some()
    }

    pub fn sync(&mut self) -> Result<bool> {
        let mut running = apps::running()?;
        let mut dirty = false;
        for app in &mut self.apps {
            let handles = if let Some(i) = running
                .iter()
                .position(|a| a.launch.eq_ignore_ascii_case(&app.launch))
            {
                running.remove(i).windows
            } else {
                Vec::new()
            };
            dirty |= app.windows.is_empty() != handles.is_empty();
            app.windows = handles;
        }
        dirty |= !running.is_empty();
        self.apps.extend(running);
        Ok(dirty)
    }

    pub fn pinned(&self) -> impl Iterator<Item = &App> {
        self.apps.iter().filter(|app| app.pinned)
    }

    pub fn load_icons(&mut self, rt: &ID2D1RenderTarget) {
        for (i, app) in self.apps.iter_mut().enumerate() {
            if i >= 64 {
                app.bitmap = None;
            } else if app.bitmap.is_none() {
                app.bitmap = apps::icon(&app.path, rt).ok();
            }
        }
        if self.downloads.is_none() {
            self.downloads = apps::icon(DOWNLOADS, rt).ok();
        }
        if self.trash.is_none() {
            self.trash = apps::icon(TRASH, rt).ok();
        }
    }

    pub fn paint(&self, rt: &ID2D1RenderTarget, white: &ID2D1SolidColorBrush) -> Result<()> {
        let tint = fill(rt, 0xf6f9ff, 0.89)?;
        let edge = fill(rt, 0xffffff, 0.58)?;
        let shadow = fill(rt, 0x08112a, 0.24)?;
        let tile = |cx: f32, cy: f32, size: f32| {
            let r = size / 2.;
            D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - r,
                    top: cy - r,
                    right: cx + r,
                    bottom: cy + r,
                },
                radiusX: r * 0.49,
                radiusY: r * 0.49,
            }
        };
        unsafe {
            let dot = fill(rt, 0x07162b, 0.93)?;
            let pinned = self.apps.iter().take_while(|a| a.pinned).count();
            if pinned > 0 && pinned < self.apps.len() {
                let x = 20. + self.slot * pinned as f32;
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: x,
                        right: x + 1.,
                        top: 51.,
                        bottom: 107.,
                    },
                    &shadow,
                );
            }
            let sep = 33. + self.slot * self.apps.len() as f32;
            rt.FillRectangle(
                &D2D_RECT_F {
                    left: sep,
                    top: 50.,
                    right: sep + 1.,
                    bottom: 108.,
                },
                &edge,
            );
            let dragged = self
                .pressed
                .filter(|&i| i < self.apps.len() && self.hover.is_some());
            for i in (0..self.apps.len() + 2)
                .filter(|&i| Some(i) != dragged)
                .chain(dragged)
            {
                let utility = i >= self.apps.len();
                let center = 20. + (i as f32 + 0.5) * self.slot + if utility { 26. } else { 0. };
                let center = if Some(i) == dragged {
                    self.hover
                        .unwrap()
                        .clamp(42., self.area.w as f32 / self.scale - 42.)
                } else {
                    center
                };
                let dx = self.hover.map_or(3., |x| (center - x) / self.slot);
                let zoom = (1. - dx.abs() / 1.55).max(0.);
                let size = self.slot * 0.77 * (1. + 0.43 * zoom);
                let jump = self
                    .bounce
                    .filter(|(idx, _)| *idx == i)
                    .map_or(0., |(_, t)| lift(t.elapsed().as_secs_f32()));
                let cy = 77. - zoom * 11. - jump;
                let cx = center + dx * zoom * 30.;
                let shape = tile(cx, cy, size);
                if !utility {
                    rt.FillRoundedRectangle(&tile(cx, cy + 2., size), &shadow);
                    rt.FillRoundedRectangle(&shape, &tint);
                    rt.DrawRoundedRectangle(&shape, &edge, 0.85, None);
                }
                let bitmap = if i == self.apps.len() {
                    self.downloads.as_ref()
                } else if utility {
                    self.trash.as_ref()
                } else {
                    self.apps[i].bitmap.as_ref()
                };
                if let Some(icon) = bitmap {
                    rt.DrawBitmap(
                        icon,
                        Some(&tile(cx, cy, size * if utility { 1. } else { 0.81 }).rect),
                        1.,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                } else {
                    rt.DrawRoundedRectangle(&tile(cx, cy, size * 0.55), white, 2., None);
                }
                if !utility && !self.apps[i].windows.is_empty() {
                    let mut point = tile(cx, 111., 5.);
                    point.radiusX = 2.5;
                    point.radiusY = 2.5;
                    rt.DrawRoundedRectangle(&point, &edge, 1.4, None);
                    rt.FillRoundedRectangle(&point, &dot);
                }
            }
        }
        Ok(())
    }

    pub fn cursor(&self) -> Result<(f32, f32)> {
        let mut p = POINT::default();
        unsafe { GetCursorPos(&mut p)? }
        Ok((
            (p.x - self.area.x) as f32 / self.scale,
            (p.y - self.area.y) as f32 / self.scale,
        ))
    }

    pub fn inside(&self, x: f32, y: f32) -> bool {
        self.pressed.is_some()
            || ((0. ..self.area.w as f32 / self.scale).contains(&x)
                && (if self.hover.is_some() { 0. } else { 37. }..124.).contains(&y))
    }

    pub fn hover(&mut self, hwnd: HWND, x: f32, y: f32) -> bool {
        if self.pressed.is_some() && unsafe { GetCapture() } != hwnd {
            self.pressed = None;
            self.hover = None;
            self.clip(hwnd);
            return true;
        }
        let next = self.inside(x, y).then_some(x);
        if self
            .preview
            .as_ref()
            .is_some_and(|p| next.and_then(|x| self.window_at(x)) != Some(p.source))
        {
            self.preview = None;
        }
        if next == self.hover {
            return false;
        }
        let clip = next.is_some() != self.hover.is_some();
        self.hover = next;
        if clip {
            self.clip(hwnd);
        }
        true
    }

    fn window_at(&self, x: f32) -> Option<HWND> {
        let index = hit(x, self.apps.len(), self.slot)?;
        self.apps.get(index)?.windows.first().copied()
    }

    pub fn preview(&mut self, enabled: bool, live: bool) {
        let Some(x) = self.hover.filter(|_| enabled && self.pressed.is_none()) else {
            self.preview = None;
            return;
        };
        if self.preview.is_some() {
            return;
        }
        if let Some(source) = self.window_at(x) {
            let center = self.area.x + (x * self.scale) as i32;
            match Preview::show(source, center, self.area.y, self.scale, live) {
                Ok(p) => self.preview = Some(p),
                Err(e) => eprintln!("Preview unavailable: {e}"),
            }
        }
    }

    pub fn clip(&self, hwnd: HWND) {
        unsafe {
            let clip = CreateRectRgn(
                0,
                if self.hover.is_some() || self.bounce.is_some() {
                    0
                } else {
                    (36. * self.scale) as i32
                },
                self.area.w,
                self.area.h,
            );
            if SetWindowRgn(hwnd, Some(clip), true) == 0 {
                let _ = DeleteObject(clip.into());
            }
        }
    }

    pub fn tick(&mut self, hwnd: HWND) {
        if self
            .bounce
            .is_none_or(|(_, start)| start.elapsed().as_millis() >= 500)
        {
            self.bounce = None;
            unsafe {
                let _ = KillTimer(Some(hwnd), BOUNCE);
            }
            self.clip(hwnd);
        }
    }

    fn pin(&mut self, i: usize, pin: bool) -> Result<bool> {
        let old = self.apps[i].pinned;
        self.apps[i].pinned = pin;
        if let Err(error) = self.save() {
            self.apps[i].pinned = old;
            return Err(error);
        }
        Ok(true)
    }

    pub fn press(&mut self, hwnd: HWND, x: f32) {
        self.preview = None;
        self.pressed = hit(x, self.apps.len(), self.slot);
        if self.pressed.is_some() {
            unsafe {
                let _ = SetCapture(hwnd);
            }
        }
    }

    pub fn release(&mut self, hwnd: HWND, x: f32, y: f32) -> Result<bool> {
        let Some(from) = self.pressed.take() else {
            return Ok(false);
        };
        unsafe {
            let _ = ReleaseCapture();
        }
        if y < -12. && self.apps.get(from).is_some_and(|a| a.pinned) {
            return self.pin(from, false);
        }
        if !(0. ..124.).contains(&y) {
            return Ok(false);
        }
        if let Some(to) = hit(x, self.apps.len(), self.slot) {
            if from == to {
                if let Some(app) = self.apps.get(from) {
                    // The shell hook may still be waiting for the next sync tick.
                    let running = apps::running()?
                        .into_iter()
                        .find(|a| a.launch.eq_ignore_ascii_case(&app.launch));
                    unsafe {
                        let fg = GetForegroundWindow();
                        let target = running.as_ref().and_then(|app| {
                            app.windows
                                .iter()
                                .find(|&&h| h == fg)
                                .or_else(|| app.windows.first())
                                .copied()
                        });
                        match (
                            action(target.map(|w| (w == fg, IsIconic(w).as_bool()))),
                            target,
                        ) {
                            (Action::Minimize, Some(w)) => {
                                ShowWindowAsync(w, SW_MINIMIZE).ok()?;
                                return Ok(false);
                            }
                            (Action::Restore, Some(w)) => {
                                ShowWindowAsync(w, SW_RESTORE).ok()?;
                                let _ = SetForegroundWindow(w);
                            }
                            (Action::Focus, Some(w)) => {
                                let _ = SetForegroundWindow(w);
                            }
                            _ => apps::open(&app.launch)?,
                        }
                        let mut animate = windows::core::BOOL(1);
                        let _ = SystemParametersInfoW(
                            SPI_GETCLIENTAREAANIMATION,
                            0,
                            Some((&mut animate as *mut windows::core::BOOL).cast()),
                            Default::default(),
                        );
                        if animate.as_bool() && SetTimer(Some(hwnd), BOUNCE, 16, None) != 0 {
                            self.bounce = Some((from, Instant::now()));
                            self.clip(hwnd);
                        }
                    }
                } else {
                    apps::open(if from == self.apps.len() {
                        DOWNLOADS
                    } else {
                        TRASH
                    })?
                }
            } else if from < self.apps.len() && to < self.apps.len() {
                let mut app = self.apps.remove(from);
                let pinned = app.pinned;
                app.pinned = true;
                self.apps.insert(to, app);
                if let Err(e) = self.save() {
                    let mut app = self.apps.remove(to);
                    app.pinned = pinned;
                    self.apps.insert(from, app);
                    return Err(e);
                }
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn menu(
        &mut self,
        hwnd: HWND,
        x: f32,
        live: &mut bool,
        gpu: &crate::render::Gpu,
    ) -> Result<bool> {
        self.preview = None;
        let i = hit(x, self.apps.len(), self.slot);
        let app = i.and_then(|idx| self.apps.get(idx));
        let recent = app.map(apps::recent).unwrap_or_default();
        unsafe {
            let menu = CreatePopupMenu()?;
            let selection = (|| -> Result<usize> {
                let add = |id: usize, title: &str| {
                    AppendMenuW(
                        menu,
                        if id == 0 { MF_GRAYED } else { MF_STRING },
                        id,
                        &HSTRING::from(title.replace('&', "&&")),
                    )
                };
                if let Some(a) = app {
                    add(0, a.name())?;
                    add(1, crate::locale::tr("Новое окно"))?;
                    add(
                        2,
                        if a.pinned {
                            crate::locale::tr("Открепить")
                        } else {
                            crate::locale::tr("Закрепить")
                        },
                    )?;
                    AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
                    add(
                        0,
                        if recent.is_empty() {
                            crate::locale::tr("Нет недавних файлов")
                        } else {
                            crate::locale::tr("Недавние файлы")
                        },
                    )?;
                    for (j, file) in recent.iter().enumerate() {
                        add(
                            10 + j,
                            &Path::new(file)
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy(),
                        )?;
                    }
                } else {
                    if i == Some(self.apps.len()) {
                        add(7, crate::locale::tr("Открыть загрузки"))?;
                    } else if i == Some(self.apps.len() + 1) {
                        add(3, crate::locale::tr("Открыть корзину"))?;
                    }
                }
                AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
                add(
                    4,
                    if self.auto_hide {
                        crate::locale::tr("Всегда показывать Dock")
                    } else {
                        crate::locale::tr("Скрывать Dock автоматически")
                    },
                )?;
                add(
                    5,
                    if *live {
                        crate::locale::tr("Перейти на обои (Eco)")
                    } else {
                        crate::locale::tr("Включить живое стекло")
                    },
                )?;
                add(6, crate::locale::tr("Выйти из glasshell"))?;
                let mut p = POINT::default();
                GetCursorPos(&mut p)?;
                let prior = GetForegroundWindow();
                let _ = SetForegroundWindow(hwnd);
                let choice =
                    crate::flyout::track(gpu, hwnd, menu, p, self.scale, crate::flyout::Kind::Dock);
                if GetForegroundWindow() == hwnd && IsWindow(Some(prior)).as_bool() {
                    let _ = SetForegroundWindow(prior);
                }
                choice
            })();
            DestroyMenu(menu)?;
            match selection? {
                1 => apps::open(&app.unwrap().launch)?,
                2 => {
                    let idx = i.unwrap();
                    return self.pin(idx, !self.apps[idx].pinned);
                }
                3 => apps::open(TRASH)?,
                7 => apps::open(DOWNLOADS)?,
                4 => {
                    self.auto_hide = !self.auto_hide;
                    if let Err(e) = self.save() {
                        self.auto_hide = !self.auto_hide;
                        return Err(e);
                    }
                }
                5 => *live = !*live,
                6 => PostQuitMessage(0),
                id if id >= 10 => apps::open(&recent[id - 10])?,
                _ => (),
            }
        }
        Ok(false)
    }
}

fn preview_size(source: SIZE, scale: f32) -> Option<(i32, i32)> {
    if source.cx <= 0 || source.cy <= 0 {
        return None;
    }
    let ratio = (272. * scale / source.cx as f32)
        .min(180. * scale / source.cy as f32)
        .min(1.);
    let fit = |n: i32| (n as f32 * ratio).round().max(1.) as i32;
    Some((fit(source.cx), fit(source.cy)))
}

struct Preview {
    hwnd: HWND,
    source: HWND,
    thumbnail: isize,
}

impl Preview {
    fn show(source: HWND, x: i32, bottom: i32, scale: f32, live: bool) -> Result<Self> {
        unsafe {
            let mut affinity = 0;
            if GetWindowDisplayAffinity(source, &mut affinity).is_ok() && affinity != 0 {
                return Err(Error::new(E_ACCESSDENIED, "Protected window"));
            }
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                windows::core::w!("STATIC"),
                windows::core::w!("glasshell.preview"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )?;
            let mut preview = Self {
                hwnd,
                source,
                thumbnail: 0,
            };
            if live {
                SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
            }
            preview.thumbnail = DwmRegisterThumbnail(hwnd, source)?;
            let source_size = DwmQueryThumbnailSourceSize(preview.thumbnail)?;
            let (w, h) = preview_size(source_size, scale)
                .ok_or_else(|| Error::new(E_FAIL, "Empty preview"))?;
            let left = (x - w / 2).clamp(0, (GetSystemMetrics(SM_CXSCREEN) - w).max(0));
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                left,
                bottom - h - 4,
                w,
                h,
                SWP_NOACTIVATE,
            )?;
            DwmUpdateThumbnailProperties(
                preview.thumbnail,
                &DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION,
                    fVisible: true.into(),
                    rcDestination: RECT {
                        right: w,
                        bottom: h,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )?;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&DWMWCP_ROUND as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
                size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
            );
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Ok(preview)
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        unsafe {
            if self.thumbnail != 0 {
                let _ = DwmUnregisterThumbnail(self.thumbnail);
            }
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn click_follows_window_state_and_bounce_settles() {
        assert_eq!(action(None), Action::Launch);
        assert_eq!(action(Some((true, false))), Action::Minimize);
        assert_eq!(action(Some((false, false))), Action::Focus);
        assert_eq!(action(Some((true, true))), Action::Restore);
        assert_eq!(action(Some((false, true))), Action::Restore);
        assert_eq!(lift(0.), 0.);
        assert!(lift(0.16) > lift(0.41));
        assert_eq!(lift(0.55), 0.);
    }
    #[test]
    fn preview_fits_source_and_screen() {
        let source = SIZE { cx: 1920, cy: 1080 };
        assert_eq!(preview_size(source, 1.), Some((272, 153)));
        assert_eq!(preview_size(SIZE { cx: 400, cy: 800 }, 1.), Some((90, 180)));
        assert_eq!(preview_size(SIZE { cx: 100, cy: 60 }, 2.), Some((100, 60)));
        assert_eq!(preview_size(SIZE::default(), 1.), None);
    }
    #[test]
    fn dock_height_tracks_desktop_reference() {
        assert_eq!((82. * scale(1280, 719)).round(), 55.);
        assert_eq!((82. * scale(1920, 1080)).round(), 82.);
        assert_eq!((82. * scale(3840, 2160)).round(), 164.);
    }
    #[test]
    fn fits_reference_and_shrinks_on_small_displays() {
        assert_eq!(slot_width(15, 1920.), 67.);
        assert!(slot_width(30, 1024.) * 32. + 66. <= 1024.);
    }
    #[test]
    fn divider_and_outer_padding_do_not_launch_apps() {
        assert_eq!(hit(0., 3, 67.), None);
        assert_eq!(hit(53., 3, 67.), Some(0));
        assert_eq!(hit(177., 3, 67.), Some(2));
        assert_eq!(hit(229., 3, 67.), None);
        assert_eq!(hit(271., 3, 67.), Some(3));
        assert_eq!(hit(312., 3, 67.), None);
        assert_eq!(hit(347., 3, 67.), Some(4));
        assert_eq!(hit(390., 3, 67.), None);
    }
}
