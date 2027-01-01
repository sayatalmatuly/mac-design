use crate::render::{Panel, Renderer};
use std::time::{Duration, Instant};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
        UI::WindowsAndMessaging::*,
    },
    core::{Error, Interface, Result},
};

pub struct Capture {
    source: IDXGIOutputDuplication,
    main: Region,
    panel: Option<Region>,
    unchanged: u64,
    last_change: Instant,
    last_poll: Instant,
    acquired: bool,
    desktop: Option<IDXGIResource>,
}

struct Region {
    staging: ID3D11Texture2D,
    previous: Vec<u8>,
}

impl Region {
    fn new(renderer: &Renderer) -> Result<Self> {
        Ok(Self {
            staging: renderer.staging()?,
            previous: Vec::new(),
        })
    }
}

fn changed(previous: &mut Vec<u8>, bytes: &[u8], width: usize, pitch: usize) -> bool {
    let stride = width * 4;
    let length = bytes.len() / pitch * stride;
    let mut different = previous.len() != length;
    previous.resize(length, 0);
    for (dst, row) in previous
        .chunks_exact_mut(stride)
        .zip(bytes.chunks_exact(pitch))
    {
        if dst != &row[..stride] {
            dst.copy_from_slice(&row[..stride]);
            different = true;
        }
    }
    different
}

impl Drop for Capture {
    fn drop(&mut self) {
        if self.acquired {
            unsafe {
                let _ = self.source.ReleaseFrame();
            }
        }
        println!("Unchanged regions skipped: {}", self.unchanged);
    }
}

impl Capture {
    pub fn start(hwnd: HWND, renderer: &Renderer, panel: Option<&Renderer>) -> Result<Self> {
        unsafe {
            SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)
                .map_err(|e| Error::new(e.code(), format!("SetWindowDisplayAffinity: {e}")))?;
            let source = renderer
                .gpu
                .output
                .DuplicateOutput(&renderer.gpu.device)
                .map_err(|e| Error::new(e.code(), format!("DuplicateOutput: {e}")))?;
            if source.GetDesc().Rotation != DXGI_MODE_ROTATION_IDENTITY {
                return Err(Error::new(E_NOTIMPL, "Rotated display"));
            }
            Ok(Self {
                source,
                main: Region::new(renderer)?,
                panel: panel.map(Region::new).transpose()?,
                unchanged: 0,
                last_change: Instant::now(),
                last_poll: Instant::now(),
                acquired: false,
                desktop: None,
            })
        }
    }

    pub fn resize(&mut self, renderer: &Renderer) -> Result<()> {
        self.main = Region::new(renderer)?;
        self.last_change = Instant::now();
        // The desktop can sit still for minutes after a window closes.
        if let Some(frame) = &self.desktop {
            self.main.queue(renderer, frame)?;
            self.main.update(renderer)?;
        } else if let Err(e) = renderer.load_wallpaper() {
            eprintln!("Dock background unavailable: {e}");
        }
        Ok(())
    }

    pub fn next(
        &mut self,
        renderer: &mut Renderer,
        hidden: bool,
        panel: Option<&mut Renderer>,
    ) -> Result<()> {
        unsafe {
            // Keep the frame while idle so DXGI can coalesce unrelated desktop damage.
            // Background animation alone should not keep an idle search panel at full rate.
            let threshold = Duration::from_millis(400);
            let idle = self.last_change.elapsed() >= threshold
                || matches!(panel.as_ref().and_then(|p|p.popup.as_ref()),Some(Panel::Search(s)) if s.last_input.elapsed() >= threshold);
            let interval: u128 = if renderer.dock.is_some() { 500 } else { 250 };
            let wait = interval.saturating_sub(self.last_poll.elapsed().as_millis());
            if idle && wait > 0 {
                match MsgWaitForMultipleObjectsEx(
                    None,
                    wait as u32,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                ) {
                    WAIT_OBJECT_0 => return Ok(()),
                    WAIT_FAILED => return Err(Error::from_thread()),
                    _ => {}
                }
            }
            self.last_poll = Instant::now();
            if std::mem::take(&mut self.acquired) {
                self.desktop = None;
                self.source.ReleaseFrame()?;
            }
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource = None;
            match self
                .source
                .AcquireNextFrame(if idle { 0 } else { 32 }, &mut info, &mut resource)
            {
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(()),
                result => result?,
            }
            self.acquired = true;
            // A pointer-only update can arrive before DXGI has any desktop pixels.
            if info.LastPresentTime == 0 {
                return Ok(());
            }
            self.desktop = resource;
            let frame = self.desktop.as_ref().unwrap();
            let mut dirty = [RECT::default(); 512];
            let mut moves = [DXGI_OUTDUPL_MOVE_RECT::default(); 342];
            let (mut d, mut m) = (0, 0);
            let bounded = (1..=8192).contains(&info.TotalMetadataBufferSize);
            if bounded {
                self.source.GetFrameDirtyRects(
                    size_of_val(&dirty) as u32,
                    dirty.as_mut_ptr(),
                    &mut d,
                )?;
                self.source.GetFrameMoveRects(
                    size_of_val(&moves) as u32,
                    moves.as_mut_ptr(),
                    &mut m,
                )?;
            }

            let dirty = &dirty[..d as usize / size_of::<RECT>()];
            let moves = &moves[..m as usize / size_of::<DXGI_OUTDUPL_MOVE_RECT>()];
            // Queue both GPU copies before the first readback so they share a driver wait.
            let mut regions = [
                (!hidden).then_some((&mut self.main, renderer)),
                self.panel.as_mut().zip(panel),
            ];
            for slot in &mut regions {
                let Some((region, target)) = slot else {
                    continue;
                };
                let a = target.area;
                let hits = |r: &RECT| a.overlaps(r.left, r.top, r.right, r.bottom);
                let damaged = !bounded
                    || dirty.iter().any(hits)
                    || moves.iter().any(|r| hits(&r.DestinationRect));
                if damaged || region.previous.is_empty() {
                    region.queue(target, frame)?;
                } else {
                    *slot = None;
                }
            }
            for (region, target) in regions.into_iter().flatten() {
                if region.update(target)? {
                    target.draw(true)?;
                    target.frames += 1;
                    self.last_change = Instant::now();
                } else {
                    self.unchanged += 1;
                }
            }
            Ok(())
        }
    }
}

impl Region {
    fn queue(&self, renderer: &Renderer, frame: &IDXGIResource) -> Result<()> {
        let a = renderer.area;
        let region = D3D11_BOX {
            left: a.x as u32,
            top: a.y as u32,
            right: (a.x + a.w) as u32,
            bottom: (a.y + a.h) as u32,
            front: 0,
            back: 1,
        };
        unsafe {
            let context = &renderer.gpu.context;
            context.CopySubresourceRegion(
                &self.staging,
                0,
                0,
                0,
                0,
                &frame.cast::<ID3D11Texture2D>()?,
                0,
                Some(&region),
            );
        }
        Ok(())
    }

    fn update(&mut self, renderer: &Renderer) -> Result<bool> {
        let a = renderer.area;
        unsafe {
            let context = &renderer.gpu.context;
            // DWM can invalidate the excluded window on every Present without changing its backdrop.
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            // Yield to the driver instead of spinning on a GPU copy.
            match context.Map(
                &self.staging,
                0,
                D3D11_MAP_READ,
                D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                Some(&mut map),
            ) {
                Err(e) if e.code() == DXGI_ERROR_WAS_STILL_DRAWING => {
                    context.Flush();
                    std::thread::sleep(Duration::from_millis(1));
                    context.Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
                }
                result => result?,
            }
            let pitch = map.RowPitch as usize;
            let bytes = std::slice::from_raw_parts(map.pData.cast::<u8>(), pitch * a.h as usize);
            let update = changed(&mut self.previous, bytes, a.w as usize, pitch);
            context.Unmap(&self.staging, 0);
            if !update {
                return Ok(false);
            }
            context.CopyResource(&renderer.background, &self.staging);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::changed;
    #[test]
    fn repeated_dxgi_damage_is_not_a_visual_change() {
        let mut last = Vec::new();
        let mut data = [0; 24];
        assert!(changed(&mut last, &data, 2, 12));
        data[9] = 9; // row padding
        assert!(!changed(&mut last, &data, 2, 12));
        data[18] = 1;
        assert!(changed(&mut last, &data, 2, 12));
        assert!(!changed(&mut last, &data, 2, 12));
    }
}
