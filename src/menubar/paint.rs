use super::{
    Item::{self, *},
    MenuBar, Slot,
    dock::fill,
    *,
};

fn round(x: f32, y: f32, w: f32, h: f32, r: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: x - w / 2.,
            top: y - h / 2.,
            right: x + w / 2.,
            bottom: y + h / 2.,
        },
        radiusX: r,
        radiusY: r,
    }
}

impl MenuBar {
    fn label(&self, item: Item) -> Option<(&str, &IDWriteTextFormat)> {
        Some(match item {
            App => (&self.title, &self.bold),
            Menu(label) => (crate::locale::tr(label), &self.regular),
            Language => (&self.language, &self.bold),
            Clock => (&self.clock, &self.regular),
            _ => return None,
        })
    }

    pub(super) fn layout(&mut self) -> Result<()> {
        self.slots.clear();
        let mut x = 6.;
        for item in [
            Logo,
            App,
            Menu("Файл"),
            Menu("Правка"),
            Menu("Вид"),
            Menu("Окно"),
        ] {
            let width = if let Some((label, font)) = self.label(item) {
                unsafe {
                    let layout = self.write.CreateTextLayout(
                        &label.encode_utf16().collect::<Vec<_>>(),
                        font,
                        600.,
                        32.,
                    )?;
                    let mut m = DWRITE_TEXT_METRICS::default();
                    layout.GetMetrics(&mut m)?;
                    m.width.ceil() + 21.
                }
            } else {
                39.
            };
            self.slots.push(Slot {
                item,
                left: x,
                right: x + width,
            });
            x += width;
        }
        let mut right = self.area.w as f32 / self.scale - 10.;
        for item in [
            Clock, Settings, Search, Battery, Wifi, Language, Mixer, Sound, Bluetooth, Camera, Mic,
            Display, More,
        ] {
            if (self.collapsed
                && (matches!(item, Display | Bluetooth | Mixer)
                    || (item == Sound && self.volume.is_none())))
                || (item == Battery && self.battery.is_none())
                || (item == Mic && !self.active.0)
                || (item == Camera && !self.active.1)
            {
                continue;
            }
            let width = match item {
                Clock => 128.,
                Settings => 46.,
                Battery => 42.,
                Sound if self.volume.is_some() => 70.,
                Mic | Camera => 44.,
                _ => 38.,
            };
            if right - width < x {
                continue;
            }
            self.slots.push(Slot {
                item,
                left: right - width,
                right,
            });
            right -= width;
        }
        Ok(())
    }

    pub(super) fn draw(&self) -> Result<()> {
        let rt = &self.surface.text;
        let white = fill(rt, 0xffffff, 0.98)?;
        let shadow = fill(rt, 0x000000, 0.70)?;
        let hover = fill(rt, 0xffffff, 0.20)?;

        let mic = fill(rt, 0xff9c00, 1.)?;
        let camera = fill(rt, 0x1ab967, 1.)?;
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                a: 0.08,
                ..Default::default()
            }));
            for s in &self.slots {
                let x = (s.left + s.right) * 0.5;
                let pill = round(x, 16., s.right - s.left - 4., 24., 12.);
                match s.item {
                    Battery => {
                        rt.DrawRoundedRectangle(&round(x, 16., 22., 11., 3.), &white, 1., None);
                        let charge = 18. * self.battery.unwrap_or_default() as f32 / 100.;
                        rt.FillRoundedRectangle(
                            &round(x - 9. + charge * 0.5, 16., charge, 7., 1.4),
                            &white,
                        );
                        rt.FillRoundedRectangle(&round(x + 13., 16., 2., 4., 1.), &white);
                    }
                    Mic => rt.FillRoundedRectangle(&pill, &mic),
                    Camera => rt.FillRoundedRectangle(&pill, &camera),
                    _ => {}
                }
                if self.hover == Some(s.item) {
                    rt.FillRoundedRectangle(&round(x, 16., s.right - s.left - 2., 26., 7.), &hover);
                }
                let percentage;
                let (label, offset) = if s.item == Sound
                    && let Some((level, muted)) = self.volume
                {
                    icon(rt, &shadow, Sound, x - 19., 17., muted);
                    icon(rt, &white, Sound, x - 19., 16., muted);
                    percentage = format!("{level}%");
                    (Some((percentage.as_str(), &self.regular)), 10.)
                } else {
                    (self.label(s.item), 0.)
                };
                if let Some((label, font)) = label {
                    let text = label.encode_utf16().collect::<Vec<_>>();
                    for (brush, y) in [(&shadow, 17.), (&white, 16.)] {
                        rt.DrawText(
                            &text,
                            font,
                            &round(x + offset, y, s.right - s.left - 2. * offset, 32., 0.).rect,
                            brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                } else {
                    icon(
                        rt,
                        &shadow,
                        s.item,
                        x,
                        17.,
                        s.item == More && self.collapsed,
                    );
                    icon(rt, &white, s.item, x, 16., s.item == More && self.collapsed);
                }
            }
            rt.EndDraw(None, None)?;
        }
        self.surface.present()
    }
}

fn icon(
    rt: &ID2D1RenderTarget,
    b: &ID2D1SolidColorBrush,
    item: Item,
    x: f32,
    y: f32,
    marked: bool,
) {
    let point = |dx: f32, dy: f32| {
        let mut p = D2D1_ELLIPSE::default().point;
        p.X = x + dx;
        p.Y = y + dy;
        p
    };
    unsafe {
        let line = |u, v, r, s| rt.DrawLine(point(u, v), point(r, s), b, 1.4, None);
        let ring = |dx, dy, r| {
            rt.DrawRoundedRectangle(&round(x + dx, y + dy, 2. * r, 2. * r, r), b, 1.3, None)
        };
        let dot = |dx, dy, r| rt.FillRoundedRectangle(&round(x + dx, y + dy, 2. * r, 2. * r, r), b);
        match item {
            Logo => {
                ring(0., 0., 7.3);
                line(-4., 0., 0., -4.);
                line(0., -4., 4., 0.);
                line(-4., 0., 0., 4.);
                line(0., 4., 4., 0.);
            }
            More => {
                let d = if marked { -1. } else { 1. };
                for dx in [-3., 3.] {
                    line(dx + 2. * d, -5., dx - 3. * d, 0.);
                    line(dx - 3. * d, 0., dx + 2. * d, 5.);
                }
            }
            Display => {
                ring(0., 0., 3.);
                for i in 0..8 {
                    let (u, v) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                    line(u * 5., v * 5., u * 7., v * 7.);
                }
            }
            Mic => {
                rt.FillRoundedRectangle(&round(x, y - 2., 5., 9., 2.5), b);
                line(-5., -1., -4., 3.);
                line(-4., 3., 0., 5.);
                line(0., 5., 4., 3.);
                line(4., 3., 5., -1.);
                line(0., 5., 0., 7.);
                line(-3., 7., 3., 7.);
            }
            Camera => {
                rt.DrawRoundedRectangle(&round(x - 1.5, y, 10., 9., 2.), b, 1.4, None);
                line(4., -1., 7., -4.);
                line(7., -4., 7., 4.);
                line(7., 4., 4., 1.);
            }
            Wifi => {
                dot(0., 5., 1.6);
                for radius in [5., 8., 11.] {
                    let mut prev = point(-0.75 * radius, 6. - 0.66 * radius);
                    for n in 1..=12 {
                        let a = -0.848 + 1.696 * n as f32 / 12.;
                        let p = point(a.sin() * radius, 6. - a.cos() * radius);
                        rt.DrawLine(prev, p, b, 1.65, None);
                        prev = p;
                    }
                }
            }
            Bluetooth => {
                line(-4., -4., 4., 4.);
                line(4., 4., 0., 7.);
                line(0., 7., 0., -7.);
                line(0., -7., 4., -4.);
                line(4., -4., -4., 4.);
            }
            Sound => {
                ring(0., 0., 4.);
                line(-6., 0., -6., 5.);
                line(6., 0., 6., 5.);
                line(-6., 0., -4., -5.);
                line(-4., -5., 0., -7.);
                line(0., -7., 4., -5.);
                line(4., -5., 6., 0.);
                dot(-5., 4., 1.8);
                dot(5., 4., 1.8);
                if marked {
                    line(-7., 7., 7., -7.);
                }
            }
            Mixer => {
                ring(0., 0., 6.4);
                line(-2., -3., 3., 0.);
                line(3., 0., -2., 3.);
                line(-2., 3., -2., -3.);
            }
            Search => {
                ring(-1.5, -1.5, 4.6);
                line(2., 2., 6., 6.);
            }
            Settings => {
                for dy in [-3.7, 3.7] {
                    rt.DrawRoundedRectangle(&round(x, y + dy, 15., 5., 2.5), b, 1.1, None);
                    dot(dy, dy, 1.9);
                }
            }
            _ => {}
        }
    }
}
