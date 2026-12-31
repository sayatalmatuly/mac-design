use super::*;
use crate::dock::fill;
use windows::Win32::Graphics::{
    Direct2D::{Common::*, *},
    DirectWrite::*,
};

fn rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        },
        radiusX: r,
        radiusY: r,
    }
}

fn hint(item: Button) -> &'static str {
    match item {
        Bluetooth => "Bluetooth",
        Wifi => "Wi-Fi",
        Theme => crate::locale::tr("Цвета Windows"),
        Display => crate::locale::tr("Параметры экрана"),
        Share => crate::locale::tr("Обмен с устройствами"),
        Project => crate::locale::tr("Проецирование"),
        Shot => crate::locale::tr("Снимок экрана"),
        Record => crate::locale::tr("Запись экрана"),
        Focus => crate::locale::tr("Фокусировка"),
        BrightnessSlider => crate::locale::tr("Яркость экрана"),
        Mute => crate::locale::tr("Включить / выкл. звук"),
        Volume => crate::locale::tr("Громкость"),
        Output => crate::locale::tr("Выбрать аудиовыход"),
        Previous => crate::locale::tr("Предыдущий трек"),
        Play => crate::locale::tr("Пуск / пауза"),
        Next => crate::locale::tr("Следующий трек"),
        Settings => crate::locale::tr("Параметры Windows"),
    }
}

impl Controls {
    pub fn paint(
        &self,
        rt: &ID2D1RenderTarget,
        white: &ID2D1SolidColorBrush,
        title: &IDWriteTextFormat,
        small: &IDWriteTextFormat,
    ) -> Result<()> {
        let s = &self.devices.state;
        let blue = fill(rt, 0x0879ff, 1.)?;
        let ink = fill(rt, 0x112532, 1.)?;
        let dim = fill(rt, 0xf5faff, 0.64)?;
        let wash = fill(rt, 0xe6f6ff, 0.21)?;
        let silent = fill(rt, 0xf9fcff, 0.36)?;
        unsafe {
            for font in [title, small] {
                font.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            }
            let label =
                |val: &str, x: f32, y: f32, w: f32, bold: bool, brush: &ID2D1SolidColorBrush| {
                    rt.DrawText(
                        &val.encode_utf16().collect::<Vec<_>>(),
                        if bold { title } else { small },
                        &rect(x, y - 10., w, 20., 0.).rect,
                        brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                };
            for &(item, x, y, w, h, r) in &BUTTONS {
                if self.hover == Some(item) {
                    rt.FillRoundedRectangle(&rect(x, y, w, h, r), &wash);
                    rt.DrawRoundedRectangle(
                        &rect(x + 1., y + 1., w - 2., h - 2., r - 1.),
                        &dim,
                        1.,
                        None,
                    );
                }
            }
            for (item, y, on) in [(Bluetooth, 44., s.bluetooth), (Wifi, 120., s.wifi)] {
                rt.FillRoundedRectangle(
                    &rect(26., y - 18., 36., 36., 18.),
                    if on == Some(true) { white } else { &wash },
                );
                glyph(
                    rt,
                    if on == Some(true) { &blue } else { white },
                    item,
                    44.,
                    y,
                    0.83,
                );
                label(hint(item), 69., y - 8., 80., true, white);
                label(
                    match on {
                        Some(true) => crate::locale::tr("Вкл."),
                        Some(false) => crate::locale::tr("Выкл."),
                        None if !self.ready => crate::locale::tr("Поиск…"),
                        None => crate::locale::tr("Параметры"),
                    },
                    69.,
                    y + 9.,
                    80.,
                    false,
                    white,
                );
            }
            let song = s.song.as_ref();
            rt.FillRoundedRectangle(&rect(178., 25., 41., 41., 9.), &ink);
            for (i, r) in [(0, 15.), (1, 11.), (2, 7.), (3, 3.)] {
                rt.DrawRoundedRectangle(
                    &rect(198.5 - r, 45.5 - r, r * 2., r * 2., r),
                    if i % 2 == 0 { &blue } else { &dim },
                    if i == 3 { 5. } else { 1.6 },
                    None,
                );
            }
            let main = song
                .map(|v| v.title.as_str())
                .filter(|t| !t.is_empty())
                .unwrap_or(if song.is_some() {
                    crate::locale::tr("Воспроизведение")
                } else {
                    crate::locale::tr("Сейчас играет")
                });
            let sub = song.map_or(crate::locale::tr("Нет сеанса"), |v| {
                v.artist.as_str()
            });
            label(main, 178., 79., 116., true, white);
            label(sub, 178., 95., 116., false, &dim);
            for (i, item) in [Previous, Play, Next].into_iter().enumerate() {
                let x = 194. + i as f32 * 40.;
                let brush = if song.is_some_and(|v| v.enabled[i]) {
                    white
                } else {
                    &silent
                };
                if item == Play && song.is_some_and(|v| v.playing) {
                    for dx in [-6., 2.] {
                        rt.FillRoundedRectangle(&rect(x + dx, 114., 4., 18., 1.5), brush);
                    }
                } else {
                    glyph(rt, brush, item, x, 123., 1.);
                }
            }
            for (item, x, y) in [
                (Theme, 44., 196.),
                (Display, 120., 196.),
                (Share, 196., 196.),
                (Project, 272., 196.),
                (Shot, 44., 272.),
                (Record, 120., 272.),
            ] {
                let selected = item == Theme && s.dark == Some(true);
                if selected {
                    rt.FillRoundedRectangle(&rect(x - 32., y - 32., 64., 64., 32.), white);
                }
                glyph(rt, if selected { &ink } else { white }, item, x, y, 1.);
            }
            rt.FillRoundedRectangle(&rect(178., 254., 36., 36., 18.), &wash);
            glyph(rt, white, Focus, 196., 272., 0.9);
            label(
                crate::locale::tr("Фокусировка"),
                219.,
                272.,
                82.,
                false,
                white,
            );
            for (item, text, y) in [
                (BrightnessSlider, crate::locale::tr("Яркость"), 348.),
                (Volume, crate::locale::tr("Звук"), 424.),
            ] {
                let level = self
                    .drag
                    .filter(|(b, _)| *b == item)
                    .map(|(_, v)| v)
                    .or_else(|| self.value(item));
                label(text, 28., y - 14., 127., true, white);
                let value = match level {
                    None if !self.ready => "…".into(),
                    None => crate::locale::tr("Параметры").into(),
                    Some(_) if item == Volume && s.muted => crate::locale::tr("Без звука").into(),
                    Some(v) => format!("{:.0}%", v * 100.),
                };
                small.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
                label(&value, 163., y - 14., 124., false, white);
                small.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
                let track = y + 10.;
                rt.FillRoundedRectangle(&rect(50., track - 2., 216., 4., 2.), &wash);
                if let Some(level) = level {
                    let width = 216. * level.clamp(0., 1.);
                    rt.FillRoundedRectangle(&rect(50., track - 2., width, 4., 2.), white);
                    if self.hover == Some(item) || self.drag.is_some_and(|d| d.0 == item) {
                        rt.FillRoundedRectangle(
                            &rect(45. + width, track - 5., 10., 10., 5.),
                            white,
                        );
                    }
                }
                if item == Volume {
                    glyph(rt, white, Mute, 33., track, 0.66);
                    if s.muted {
                        line(rt, white, 26., track + 7., 40., track - 7., 1.8);
                    }
                    rt.FillRoundedRectangle(&rect(264., track - 12., 24., 24., 12.), white);
                    glyph(rt, &blue, Output, 276., track, 0.58);
                } else {
                    glyph(rt, white, Display, 33., track, 0.46);
                    glyph(rt, white, Display, 281., track, 0.7);
                }
            }
            small.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let footer = if s.error.is_some() {
                crate::locale::tr("Недоступно")
            } else {
                hint(self.hover.unwrap_or(Settings))
            };
            label(footer, 81., 484., 154., false, white);
            small.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
        }
        Ok(())
    }
}

fn line(rt: &ID2D1RenderTarget, b: &ID2D1SolidColorBrush, x: f32, y: f32, u: f32, v: f32, w: f32) {
    let mut a = D2D1_ELLIPSE::default().point;
    let mut end = a;
    a.X = x;
    a.Y = y;
    end.X = u;
    end.Y = v;
    unsafe { rt.DrawLine(a, end, b, w, None) }
}

fn glyph(rt: &ID2D1RenderTarget, b: &ID2D1SolidColorBrush, item: Button, x: f32, y: f32, k: f32) {
    unsafe {
        let stroke = |a: f32, c: f32, d: f32, e: f32| {
            line(
                rt,
                b,
                x + a * k,
                y + c * k,
                x + d * k,
                y + e * k,
                (2. * k).max(1.1),
            )
        };
        let outline = |a: f32, c: f32, w: f32, h: f32, r: f32| {
            rt.DrawRoundedRectangle(
                &rect(x + k * a, y + k * c, w * k, h * k, r * k),
                b,
                (1.9 * k).max(1.1),
                None,
            )
        };
        let disc = |a: f32, c: f32, r: f32| {
            rt.FillRoundedRectangle(
                &rect(
                    x + (a - r) * k,
                    y + (c - r) * k,
                    r * 2. * k,
                    r * 2. * k,
                    r * k,
                ),
                b,
            )
        };
        let arc = |r: f32, start: f32, end: f32, c: f32| {
            for i in 0..16 {
                let at = |n: i32| start + (end - start) * n as f32 / 16.;
                let a = at(i);
                let d = at(i + 1);
                stroke(r * a.cos(), c + r * a.sin(), r * d.cos(), c + r * d.sin());
            }
        };
        match item {
            Bluetooth => {
                stroke(-6., -6., 6., 6.);
                stroke(6., 6., 0., 10.);
                stroke(0., 10., 0., -10.);
                stroke(0., -10., 6., -6.);
                stroke(6., -6., -6., 6.);
            }
            Wifi => {
                for r in [6., 11., 16.] {
                    arc(r, -2.39, -0.75, 8.);
                }
                disc(0., 8., 1.8);
            }
            Theme => {
                outline(-10., -10., 20., 20., 10.);
                for i in -9..10 {
                    let v = i as f32;
                    stroke(0., v, (95. - v * v).sqrt(), v);
                }
                disc(-4.7, 0., 2.1);
            }
            Display => {
                outline(-5., -5., 10., 10., 5.);
                for i in 0..8 {
                    let (a, c) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                    stroke(a * 8., c * 8., a * 12., c * 12.);
                }
            }
            Share => {
                for (dx, dy) in [(-7., 0.), (7., -8.), (7., 8.)] {
                    outline(dx - 3., dy - 3., 6., 6., 3.);
                }
                stroke(-4., -1., 4., -7.);
                stroke(-4., 1., 4., 7.);
            }
            Project => {
                outline(-12., -8., 18., 13., 2.);
                outline(-3., -2., 15., 10., 1.5);
                stroke(4., 8., 4., 11.);
                stroke(0., 11., 8., 11.);
            }
            Shot => {
                for a in [-1., 1.] {
                    for c in [-1., 1.] {
                        stroke(a * 6., c * 10., a * 11., c * 10.);
                        stroke(a * 11., c * 10., a * 11., c * 5.);
                    }
                }
                outline(-6., -4., 12., 9., 2.);
                disc(0., 0., 2.);
            }
            Record => {
                outline(-10., -10., 20., 20., 10.);
                disc(0., 0., 4.4);
            }
            Focus => {
                for i in -9..10 {
                    let v = i as f32;
                    let edge = (95. - v * v).sqrt();
                    let inner = if v < 4. {
                        4. - (81. - (v + 5.) * (v + 5.)).max(0.).sqrt()
                    } else {
                        edge
                    };
                    if -edge < inner {
                        stroke(-edge, v, inner.min(edge), v);
                    }
                }
            }
            Output => {
                arc(11., -0.75, 3.9, 0.);
                arc(7., -0.6, 3.74, 0.);
                stroke(0., 0., -5., 10.);
                stroke(-5., 10., 5., 10.);
                stroke(5., 10., 0., 0.);
            }
            Mute => {
                outline(-10., -3., 5., 6., 1.);
                stroke(-5., -3., 1., -8.);
                stroke(1., -8., 1., 8.);
                stroke(1., 8., -5., 3.);
                arc(6., -0.68, 0.68, 0.);
                arc(10., -0.72, 0.72, 0.);
            }
            Previous | Play | Next => {
                let d = if item == Previous { -1. } else { 1. };
                let count = if item == Play { 1 } else { 2 };
                let r = if count == 1 { 9. } else { 6. };
                for j in 0..count {
                    let start = if count == 1 {
                        -6.
                    } else {
                        -10. + 10. * j as f32
                    };
                    for i in 0..=(r as i32 * 2) {
                        let h = i as f32 - r;
                        stroke(d * start, h, d * (start + (r - h.abs()) * 1.6), h);
                    }
                }
            }
            _ => {}
        }
    }
}
