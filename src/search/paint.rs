use super::*;
use crate::dock::fill;
use windows::{
    Win32::Graphics::{
        Direct2D::{Common::*, *},
        DirectWrite::*,
    },
    core::{PCWSTR, w},
};

fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

impl Search {
    pub fn paint(
        &self,
        rt: &ID2D1RenderTarget,
        white: &ID2D1SolidColorBrush,
        title: &IDWriteTextFormat,
        small: &IDWriteTextFormat,
    ) -> Result<()> {
        unsafe {
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let font = |name: PCWSTR, size| {
                write.CreateTextFormat(
                    name,
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("ru-RU"),
                )
            };
            let input = font(w!("Segoe UI Variable"), 24.)?;
            let icons = font(w!("Segoe Fluent Icons"), 18.)?;
            for f in [&input, &icons, title, small] {
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            }
            let dim = fill(rt, 0xe0efff, 0.77)?;
            let wash = fill(rt, 0xe4f5ff, 0.13)?;
            let accent = fill(rt, 0x3888fc, 0.76)?;
            let highlight = fill(rt, 0x6fbaff, 0.95)?;
            let pill = |x, y, w, h, r, b: &ID2D1SolidColorBrush| {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: rect(x, y, w, h),
                        radiusX: r,
                        radiusY: r,
                    },
                    b,
                )
            };
            let label = |s: &str, x, y, w, h, f: &IDWriteTextFormat, b: &ID2D1SolidColorBrush| {
                rt.DrawText(
                    &s.encode_utf16().collect::<Vec<_>>(),
                    f,
                    &rect(x, y, w, h),
                    b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            };
            label("\u{e721}", 43., 24., 33., 54., &icons, white);
            let measure = |text: &str| -> Result<f32> {
                if text.is_empty() {
                    return Ok(0.);
                }
                let layout = write.CreateTextLayout(
                    &text.encode_utf16().collect::<Vec<_>>(),
                    &input,
                    4096.,
                    54.,
                )?;
                let mut m = DWRITE_TEXT_METRICS::default();
                layout.GetMetrics(&mut m)?;
                Ok(m.widthIncludingTrailingWhitespace)
            };
            let value = &self.input.text;
            let cursor = measure(&value[..self.input.caret])?;
            let start = 80. - (cursor - 486.).max(0.);
            rt.PushAxisAlignedClip(&rect(78., 24., 497., 54.), D2D1_ANTIALIAS_MODE_ALIASED);
            if value.is_empty() {
                label(
                    crate::locale::tr("Поиск"),
                    84.,
                    24.,
                    480.,
                    54.,
                    &input,
                    &dim,
                );
            } else {
                if self.input.select_all {
                    pill(start, 34., measure(value)?, 34., 4., &accent);
                }
                label(value, start, 24., 4096., 54., &input, white);
            }
            if !self.input.select_all || value.is_empty() {
                pill(start + cursor, 36., 2., 30., 1., &highlight);
            }
            rt.PopAxisAlignedClip();
            pill(586., 37., 48., 26., 9., &wash);
            small.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            label(
                if value.is_empty() {
                    "Esc"
                } else {
                    crate::locale::tr("Сброс")
                },
                586.,
                37.,
                48.,
                26.,
                small,
                &dim,
            );
            title.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            for (i, (_, name)) in TABS.iter().enumerate() {
                let x = LEFT[i];
                let w = LEFT[i + 1] - x;
                if i == self.tab {
                    pill(x, 86., w, 30., 15., &wash);
                }
                label(
                    crate::locale::tr(name),
                    x,
                    86.,
                    w,
                    30.,
                    title,
                    if self.tab == i { white } else { &dim },
                );
            }
            pill(36., 129., 596., 1., 0., &wash);
            let empty = match &self.reply {
                None => Some(crate::locale::tr("Ищем…")),
                Some(r) if !r.items.is_empty() => None,
                Some(r) if !r.hint.is_empty() => Some(r.hint),
                _ if TABS[self.tab].0 == Kind::File && value.trim().is_empty() => {
                    Some(crate::locale::tr("Введите часть имени файла"))
                }
                _ if TABS[self.tab].0 == Kind::Clip && value.trim().is_empty() => {
                    Some(crate::locale::tr("В буфере нет доступного текста"))
                }
                _ => Some(crate::locale::tr("Ничего не найдено")),
            };
            if let Some(message) = empty {
                label(message, 40., 250., 588., 60., title, &dim);
            }
            title.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            small.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            icons.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let mut footer = if self.hotkey {
                crate::locale::tr("Alt+Space   ·   Открыть или закрыть")
            } else {
                crate::locale::tr("Alt+Space недоступен   ·   Используйте лупу")
            };
            let mut action = crate::locale::tr("Enter   Открыть");
            if TABS[self.tab].0 == Kind::Clip {
                footer = crate::locale::tr("Текст из буфера и истории Windows");
                action = crate::locale::tr("Enter   В буфер");
            }
            if let Some(r) = &self.reply {
                if !r.hint.is_empty() {
                    footer = r.hint;
                }
                for (index, item) in r.items.iter().enumerate().skip(self.first).take(VISIBLE) {
                    let y = TOP + (index - self.first) as f32 * ROW;
                    let active = index == self.selected;
                    if active {
                        pill(28., y + 1., 612., ROW - 2., 14., &accent);
                    }
                    let (glyph, sub, color) = match item.kind {
                        Kind::App => ("\u{e71d}", crate::locale::tr("Приложение"), 0x2374e3),
                        Kind::File => ("\u{e7c3}", item.target.as_str(), 0x218f91),
                        Kind::Setting => {
                            let (icon, color) = match item.target.as_str() {
                                "ms-settings:display" => ("\u{e7f4}", 0x4455c5),
                                "ms-settings:sound" => ("\u{e767}", 0xc85673),
                                "ms-settings:bluetooth" => ("\u{e702}", 0x2475ee),
                                "ms-settings:network-wifi" => ("\u{e701}", 0x228bac),
                                _ => ("\u{e713}", 0x607993),
                            };
                            (icon, crate::locale::tr("Параметры Windows"), color)
                        }
                        Kind::Clip => (
                            "\u{e77f}",
                            if item.clip.is_some() {
                                crate::locale::tr("История буфера")
                            } else {
                                crate::locale::tr("Сейчас в буфере")
                            },
                            0x9361cf,
                        ),
                        Kind::All => unreachable!(),
                    };
                    pill(41., y + 9., 34., 34., 10., &fill(rt, color, 0.87)?);
                    if self.tab == 0
                        && value.trim().is_empty()
                        && let Some(Some(icon)) = self.icons.get(index)
                    {
                        rt.DrawBitmap(
                            icon,
                            Some(&rect(44., y + 12., 28., 28.)),
                            1.,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    } else {
                        label(glyph, 41., y + 9., 34., 34., &icons, white);
                    }
                    label(
                        &item.name.replace(['\n', '\r', '\t'], " "),
                        87.,
                        y + 6.,
                        500.,
                        21.,
                        title,
                        white,
                    );
                    label(sub, 87., y + 25., 500., 19., small, &dim);
                    if active {
                        label("\u{e751}", 594., y, 30., ROW, &icons, &dim);
                    }
                }
                if r.items.len() > VISIBLE {
                    let span = VISIBLE as f32 * ROW;
                    let h = span * VISIBLE as f32 / r.items.len() as f32;
                    let start = TOP + span * self.first as f32 / r.items.len() as f32;
                    pill(644., start, 3., h.max(5.), 1.5, &dim);
                }
            }
            pill(36., 458., 596., 1., 0., &wash);
            label(footer, 42., 460., 313., 33., small, &dim);
            label(
                crate::locale::tr("Tab   Разделы       ↑ ↓   Выбор"),
                362.,
                460.,
                166.,
                33.,
                small,
                &dim,
            );
            label(action, 541., 460., 97., 33., small, white);
            Ok(())
        }
    }
}
