use crate::geometry::Area;
use crate::{controls::Controls, dock::Dock, search::Search};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::*,
            Direct3D11::*,
            DirectComposition::*,
            DirectWrite::*,
            Dxgi::{Common::*, *},
            Imaging::*,
        },
        System::Com::*,
        UI::WindowsAndMessaging::{SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, SetWindowTextW},
    },
    core::{Error, HSTRING, Interface, Result, w},
};

#[derive(Clone)]
pub struct Gpu {
    composition: IDCompositionDevice,
    factory: IDXGIFactory2,
    pub device: ID3D11Device,
    pub output: IDXGIOutput1,
    pub context: ID3D11DeviceContext,
}

pub enum Panel {
    Controls(Controls),
    Search(Search),
}

pub struct Renderer {
    pub dock: Option<Dock>,
    pub popup: Option<Panel>,
    pub gpu: Gpu,
    pub background: ID3D11Texture2D,
    pub area: Area,
    pub frames: u64,
    snapshot_pending: std::cell::Cell<bool>,
    surface: Surface,
    search_layer: Option<ID2D1BitmapRenderTarget>,
    ps: ID3D11PixelShader,
    resource: ID3D11ShaderResourceView,
    view: ID3D11RenderTargetView,
    white: ID2D1SolidColorBrush,
    title: IDWriteTextFormat,
    status: IDWriteTextFormat,
}

pub struct Surface {
    swap: IDXGISwapChain1,
    _target: IDCompositionTarget,
    pub text: ID2D1RenderTarget,
}

impl Surface {
    fn new(
        hwnd: HWND,
        area: Area,
        render_dpi: f32,
        factory: &IDXGIFactory2,
        device: &ID3D11Device,
        composition: &IDCompositionDevice,
    ) -> Result<Self> {
        unsafe {
            let (width, height) = (area.w as u32, area.h as u32);
            let format = DXGI_FORMAT_B8G8R8A8_UNORM;
            let samples = DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            };
            let swap = factory.CreateSwapChainForComposition(
                device,
                &DXGI_SWAP_CHAIN_DESC1 {
                    Width: width,
                    Height: height,
                    Format: format,
                    SampleDesc: samples,
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                    ..Default::default()
                },
                None,
            )?;
            let target = composition.CreateTargetForHwnd(hwnd, true)?;
            let visual = composition.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            composition.Commit()?;

            let surface: IDXGISurface = swap.GetBuffer(0)?;
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let text = d2d.CreateDxgiSurfaceRenderTarget(
                &surface,
                &D2D1_RENDER_TARGET_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: render_dpi,
                    dpiY: render_dpi,
                    ..Default::default()
                },
            )?;
            Ok(Self {
                swap,
                _target: target,
                text,
            })
        }
    }

    pub fn present(&self) -> Result<()> {
        unsafe { self.swap.Present(1, DXGI_PRESENT(0)).ok() }
    }
}

fn primary() -> Result<(IDXGIFactory2, IDXGIAdapter, IDXGIOutput1)> {
    unsafe {
        let factory: IDXGIFactory2 = CreateDXGIFactory1()?;
        for i in 0.. {
            let adapter = factory.EnumAdapters(i)?;
            let mut j = 0;
            while let Ok(output) = adapter.EnumOutputs(j) {
                let desc = output.GetDesc()?;
                if desc.AttachedToDesktop.as_bool()
                    && desc.DesktopCoordinates.left == 0
                    && desc.DesktopCoordinates.top == 0
                {
                    return Ok((factory, adapter, output.cast()?));
                }
                j += 1;
            }
        }
        unreachable!()
    }
}

impl Gpu {
    pub fn panel(&self, hwnd: HWND, area: Area, scale: f32) -> Result<Surface> {
        Surface::new(
            hwnd,
            area,
            scale * 96.,
            &self.factory,
            &self.device,
            &self.composition,
        )
    }
}

impl Renderer {
    pub fn new(hwnd: HWND, area: Area, dpi: u32, dock: Option<Dock>) -> Result<Self> {
        unsafe {
            let (factory, adapter, output) = primary()?;
            let name = adapter.GetDesc()?.Description;
            let bounds = output.GetDesc()?.DesktopCoordinates;
            let display = format!(
                "glasshell | {}x{} | {} | {} DPI",
                bounds.right,
                bounds.bottom,
                String::from_utf16_lossy(&name).trim_end_matches('\0'),
                dpi
            );
            SetWindowTextW(hwnd, &HSTRING::from(&display))?;
            println!("{display}");
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device = device.unwrap();
            let context = context.unwrap();
            let composition: IDCompositionDevice =
                DCompositionCreateDevice(&device.cast::<IDXGIDevice>()?)?;
            let render_dpi = dock.as_ref().map_or(dpi as f32, |d| d.scale * 96.);

            let gpu = Gpu {
                device,
                context,
                output,
                composition,
                factory,
            };
            Self::attach(gpu, hwnd, area, render_dpi, dock, None)
        }
    }

    pub fn popup(&self, hwnd: HWND, area: Area, scale: f32, panel: Panel) -> Result<Self> {
        let mut renderer =
            Self::attach(self.gpu.clone(), hwnd, area, scale * 96., None, Some(panel))?;
        if let Some(Panel::Search(search)) = &mut renderer.popup {
            let layer = unsafe {
                renderer.surface.text.CreateCompatibleRenderTarget(
                    None,
                    None,
                    None,
                    D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
                )?
            };
            search.icons = self
                .dock
                .iter()
                .flat_map(Dock::pinned)
                .take(3)
                .map(|app| crate::apps::icon(&app.path, &layer).ok())
                .collect();
            renderer.search_layer = Some(layer);
        }
        Ok(renderer)
    }

    fn attach(
        gpu: Gpu,
        hwnd: HWND,
        area: Area,
        render_dpi: f32,
        mut dock: Option<Dock>,
        popup: Option<Panel>,
    ) -> Result<Self> {
        unsafe {
            let device = &gpu.device;
            let context = &gpu.context;
            // Keep the D2D target and icon bitmaps alive as the Dock grows and shrinks.
            let mut capacity = area;
            if dock.is_some() {
                capacity.w = gpu.output.GetDesc()?.DesktopCoordinates.right;
            }
            let surface = Surface::new(
                hwnd,
                capacity,
                render_dpi,
                &gpu.factory,
                device,
                &gpu.composition,
            )?;
            let back: ID3D11Texture2D = surface.swap.GetBuffer(0)?;
            let mut view = None;
            device.CreateRenderTargetView(&back, None, Some(&mut view))?;
            let (background, resource) = Self::backdrop(device, area)?;
            let mut sampler = None;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxAnisotropy: 1,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            let (mut vs, mut ps) = (None, None);
            device.CreateVertexShader(
                include_bytes!(concat!(env!("OUT_DIR"), "/vs")),
                None,
                Some(&mut vs),
            )?;
            device.CreatePixelShader(
                if matches!(popup, Some(Panel::Search(_))) {
                    include_bytes!(concat!(env!("OUT_DIR"), "/search"))
                } else if popup.is_some() {
                    include_bytes!(concat!(env!("OUT_DIR"), "/controls"))
                } else if dock.is_some() {
                    include_bytes!(concat!(env!("OUT_DIR"), "/dock"))
                } else {
                    include_bytes!(concat!(env!("OUT_DIR"), "/ps"))
                },
                None,
                Some(&mut ps),
            )?;
            context.VSSetShader(vs.as_ref(), None);
            context.PSSetSamplers(0, Some(&[sampler]));
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            let text = &surface.text;
            let white = text.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.,
                    g: 1.,
                    b: 1.,
                    a: 1.,
                },
                None,
            )?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let font = |size, weight| {
                write.CreateTextFormat(
                    w!("Segoe UI Variable"),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-US"),
                )
            };
            if let Some(d) = &mut dock {
                d.load_icons(text);
            }
            Ok(Self {
                dock,
                popup,
                gpu,
                ps: ps.unwrap(),
                resource,
                background,
                area,
                frames: 0,
                snapshot_pending: std::cell::Cell::new(
                    std::env::args().any(|arg| arg == "--snapshot"),
                ),
                surface,
                search_layer: None,
                view: view.unwrap(),
                white,
                title: font(13., DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                status: font(11.5, DWRITE_FONT_WEIGHT_NORMAL)?,
            })
        }
    }

    fn backdrop(
        device: &ID3D11Device,
        area: Area,
    ) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView)> {
        unsafe {
            let mut texture = None;
            device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: area.w as u32,
                    Height: area.h as u32,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    MipLevels: 1,
                    ArraySize: 1,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut texture),
            )?;
            let background = texture.unwrap();
            let mut resource = None;
            device.CreateShaderResourceView(&background, None, Some(&mut resource))?;
            Ok((background, resource.unwrap()))
        }
    }

    pub fn layout_dock(&mut self, hwnd: HWND, width: i32, height: i32) -> Result<bool> {
        let dock = self.dock.as_mut().unwrap();
        dock.layout(width, height);
        dock.load_icons(&self.surface.text);
        let area = dock.area;
        let resized = self.area != area;
        if resized {
            unsafe {
                (self.background, self.resource) = Self::backdrop(&self.gpu.device, area)?;
                SetWindowPos(
                    hwnd,
                    None,
                    area.x,
                    area.y,
                    area.w,
                    area.h,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                )?;
            }
            self.area = area;
        }
        if let Ok((x, y)) = dock.cursor() {
            dock.hover(hwnd, x, y);
        }
        dock.clip(hwnd);
        Ok(resized)
    }

    pub fn wallpaper(&self) -> Result<()> {
        if let Err(e) = self.load_wallpaper() {
            eprintln!("Wallpaper unavailable: {e}");
        }
        self.draw(false)
    }

    pub fn load_wallpaper(&self) -> Result<()> {
        // Windows maintains a transcoded copy, including when the original file is offline.
        let root =
            std::env::var_os("APPDATA").ok_or_else(|| Error::new(E_FAIL, "Missing APPDATA"))?;
        let file =
            std::path::PathBuf::from(root).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
        unsafe {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let decoder = wic.CreateDecoderFromFilename(
                &HSTRING::from(file.as_os_str()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )?;
            let frame = decoder.GetFrame(0)?;
            let scaler = wic.CreateBitmapScaler()?;
            let screen = self.gpu.output.GetDesc()?.DesktopCoordinates;
            // shortcut: stretch layout on the primary display, add fit/fill for other wallpaper styles.
            scaler.Initialize(
                &frame,
                screen.right as u32,
                screen.bottom as u32,
                WICBitmapInterpolationModeLinear,
            )?;
            let converter = wic.CreateFormatConverter()?;
            converter.Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.,
                WICBitmapPaletteTypeCustom,
            )?;
            let Area { x, y, w, h } = self.area;
            let mut pixels = vec![0u8; (w * h * 4) as usize];
            converter.CopyPixels(
                &WICRect {
                    X: x,
                    Y: y,
                    Width: w,
                    Height: h,
                },
                (w * 4) as u32,
                &mut pixels,
            )?;
            self.gpu.context.UpdateSubresource(
                &self.background,
                0,
                None,
                pixels.as_ptr().cast(),
                (w * 4) as u32,
                0,
            );
            Ok(())
        }
    }

    pub fn draw(&self, live: bool) -> Result<()> {
        self.paint(if live { "Live" } else { "Eco" })?;
        if self.snapshot_pending.get()
            && self.popup.as_ref().is_none_or(|p| match p {
                Panel::Controls(c) => c.ready,
                Panel::Search(s) => s.snapshot_ready(),
            })
        {
            self.snapshot_pending.set(false);
            self.snapshot(if matches!(self.popup, Some(Panel::Search(_))) {
                w!("target/search.png")
            } else if self.popup.is_some() {
                w!("target/controls.png")
            } else if self.dock.is_some() {
                w!("target/dock.png")
            } else if live {
                w!("target/live.png")
            } else {
                w!("target/eco.png")
            })?;
        }
        self.surface.present()
    }

    fn paint(&self, status: &str) -> Result<()> {
        unsafe {
            let context = &self.gpu.context;
            context.PSSetShader(&self.ps, None);
            context.PSSetShaderResources(0, Some(&[Some(self.resource.clone())]));
            context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: self.area.w as f32,
                Height: self.area.h as f32,
                MaxDepth: 1.,
                ..Default::default()
            }]));
            context.OMSetRenderTargets(Some(&[Some(self.view.clone())]), None);
            context.Draw(3, 0);
            context.PSSetShaderResources(0, Some(&[None]));
            context.PSSetShader(None, None);
            self.gpu.context.OMSetRenderTargets(None, None);
            if let Some(Panel::Search(s)) = &self.popup {
                let layer = self.search_layer.as_ref().unwrap();
                // A change behind the glass does not invalidate the search text or icons.
                if s.dirty.replace(false) {
                    layer.BeginDraw();
                    layer.Clear(None);
                    let result = s.paint(layer, &self.white, &self.title, &self.status);
                    layer.EndDraw(None, None)?;
                    result?;
                }
                let bitmap = layer.GetBitmap()?;
                self.surface.text.BeginDraw();
                self.surface.text.DrawBitmap(
                    &bitmap,
                    None,
                    1.,
                    D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                    None,
                );
                return self.surface.text.EndDraw(None, None);
            }
            self.surface.text.BeginDraw();
            if let Some(Panel::Controls(c)) = &self.popup {
                let result = c.paint(&self.surface.text, &self.white, &self.title, &self.status);
                self.surface.text.EndDraw(None, None)?;
                return result;
            }
            if let Some(dock) = &self.dock {
                let result = dock.paint(&self.surface.text, &self.white);
                self.surface.text.EndDraw(None, None)?;
                return result;
            }
            for (label, font, top) in [
                ("glasshell", &self.title, 26.5),
                (status, &self.status, 44.),
            ] {
                self.surface.text.DrawText(
                    &label.encode_utf16().collect::<Vec<_>>(),
                    font,
                    &D2D_RECT_F {
                        left: 69.,
                        top,
                        right: 148.,
                        bottom: 70.,
                    },
                    &self.white,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            self.surface.text.EndDraw(None, None)
        }
    }

    pub fn staging(&self) -> Result<ID3D11Texture2D> {
        self.staging_for(&self.background)
    }

    fn staging_for(&self, texture: &ID3D11Texture2D) -> Result<ID3D11Texture2D> {
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut desc);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.MiscFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut staging = None;
            self.gpu
                .device
                .CreateTexture2D(&desc, None, Some(&mut staging))?;
            Ok(staging.unwrap())
        }
    }

    // Opt-in readback of the small premultiplied surface before Present, never the desktop.
    fn snapshot(&self, file: windows::core::PCWSTR) -> Result<Vec<u8>> {
        self.snapshot_surface(&self.surface, file)
    }

    pub fn snapshot_surface(
        &self,
        surface: &Surface,
        file: windows::core::PCWSTR,
    ) -> Result<Vec<u8>> {
        unsafe {
            let back: ID3D11Texture2D = surface.swap.GetBuffer(0)?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            back.GetDesc(&mut desc);
            if surface.swap == self.surface.swap {
                desc.Width = self.area.w as u32;
            }
            let staging = self.staging_for(&back)?;
            self.gpu.context.CopyResource(&staging, &back);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.gpu
                .context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let stride = desc.Width * 4;
            let mut pixels = Vec::with_capacity((stride * desc.Height) as usize);
            for row in 0..desc.Height {
                let start = map.pData.cast::<u8>().add((row * map.RowPitch) as usize);
                pixels.extend_from_slice(std::slice::from_raw_parts(start, stride as usize));
            }
            self.gpu.context.Unmap(&staging, 0);
            for pixel in pixels.as_chunks_mut::<4>().0 {
                if let Some(alpha) = std::num::NonZeroU32::new(pixel[3] as u32) {
                    for c in &mut pixel[..3] {
                        *c = ((*c as u32 * 255 / alpha).min(255)) as u8;
                    }
                }
            }
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = wic.CreateStream()?;
            stream.InitializeFromFilename(file, GENERIC_WRITE.0)?;
            let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.unwrap();
            frame.Initialize(None)?;
            frame.SetSize(desc.Width, desc.Height)?;
            let mut format = GUID_WICPixelFormat32bppBGRA;
            frame.SetPixelFormat(&mut format)?;
            if format != GUID_WICPixelFormat32bppBGRA {
                return Err(Error::new(E_FAIL, "PNG requires BGRA"));
            }
            frame.WritePixels(desc.Height, stride, &pixels)?;
            frame.Commit()?;
            encoder.Commit()?;
            Ok(pixels)
        }
    }
}

#[test]
#[ignore = "requires Windows desktop and D3D11"]
fn rim_refracts_a_stripe_after_present() -> Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP,
            w!("STATIC"),
            w!("glasshell test"),
            WS_POPUP,
            0,
            0,
            164,
            88,
            None,
            None,
            None,
            None,
        )?;
        let r = Renderer::new(hwnd, Area::capsule(1920, 96), 96, None)?;
        let mut bg = vec![0xff808080u32; 164 * 88];
        r.gpu
            .context
            .UpdateSubresource(&r.background, 0, None, bg.as_ptr().cast(), 656, 0);
        r.paint("Test")?;
        let neutral = r.snapshot(w!("target/neutral.png"))?;
        let center = 4 * (164 * 24 + 82);
        let [b, g, red, alpha] = neutral[center..center + 4] else {
            unreachable!()
        };
        assert!(
            b.max(g).max(red) - b.min(g).min(red) <= 1,
            "gray acquired a tint: {b} {g} {red}"
        );
        assert!((1..=220).contains(&alpha), "glass opacity: {alpha}");
        r.surface.present()?;
        bg.fill(0xff112635);
        for y in 0..88 {
            for x in 0..164 {
                if (18..25).contains(&y)
                    || (102..118).contains(&(x + y / 2))
                    || (58..63).contains(&y)
                {
                    bg[164 * y + x] = 0xffc6faff;
                }
            }
        }
        r.gpu
            .context
            .UpdateSubresource(&r.background, 0, None, bg.as_ptr().cast(), 656, 0);
        r.paint("Test")?;
        let pixels = r.snapshot(w!("target/stripes.png"))?;
        assert_eq!(pixels[3], 0, "transparent corner");
        let blue = |y: usize| pixels[4 * (164 * y + 82)];
        assert!(
            blue(14) > blue(18) + 40,
            "the bright stripe should bend into the rim"
        );
        drop(r);
        DestroyWindow(hwnd)?;
        CoUninitialize();
    }
    Ok(())
}
