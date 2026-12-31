use windows::{
    Win32::{
        Devices::Display::*,
        Foundation::*,
        Graphics::Gdi::*,
        System::{Com::*, Rpc::*, Variant::VARIANT, Wmi::*},
    },
    core::{BSTR, Error, Result, w},
};

pub(super) enum Brightness {
    Internal(IWbemServices),
    External(HANDLE, u32, u32),
}

fn query(wmi: &IWbemServices, sql: &str, field: windows::core::PCWSTR) -> Result<VARIANT> {
    unsafe {
        let rows = wmi.ExecQuery(
            &BSTR::from("WQL"),
            &BSTR::from(sql),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY | WBEM_FLAG_ENSURE_LOCATABLE,
            None,
        )?;
        let mut row = [None];
        let mut n = 0;
        rows.Next(700, &mut row, &mut n).ok()?;
        let mut value = VARIANT::default();
        row[0]
            .as_ref()
            .ok_or_else(|| Error::from_hresult(E_FAIL))?
            .Get(field, 0, &mut value, None, None)?;
        Ok(value)
    }
}

fn internal() -> Result<IWbemServices> {
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let empty = BSTR::new();
        let wmi = locator.ConnectServer(
            &BSTR::from(r"ROOT\WMI"),
            &empty,
            &empty,
            &empty,
            0,
            &empty,
            None,
        )?;
        CoSetProxyBlanket(
            &wmi,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )?;
        Ok(wmi)
    }
}

impl Brightness {
    pub fn detect() -> Option<Self> {
        if let Ok(wmi) = internal() {
            let display = Self::Internal(wmi);
            if display.value().is_some() {
                return Some(display);
            }
        }
        unsafe {
            let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
            let mut count = 0;
            GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count).ok()?;
            if count != 1 {
                return None;
            }
            let mut physical = [PHYSICAL_MONITOR::default()];
            GetPhysicalMonitorsFromHMONITOR(monitor, &mut physical).ok()?;
            let handle = physical[0].hPhysicalMonitor;
            let (mut caps, mut min, mut max) = (0, 0, 0);
            if GetMonitorCapabilities(handle, &mut caps, &mut 0) != 0
                && caps & MC_CAPS_BRIGHTNESS != 0
                && GetMonitorBrightness(handle, &mut min, &mut 0, &mut max) != 0
                && max > min
            {
                return Some(Self::External(handle, min, max));
            }
            let _ = DestroyPhysicalMonitor(handle);
            None
        }
    }
    pub fn value(&self) -> Option<f32> {
        match self {
            Self::Internal(wmi) => {
                let v = query(
                    wmi,
                    "SELECT CurrentBrightness FROM WmiMonitorBrightness WHERE Active=TRUE",
                    w!("CurrentBrightness"),
                )
                .ok()?;
                Some(u32::try_from(&v).ok()?.min(100) as f32 / 100.)
            }
            Self::External(m, min, max) => unsafe {
                let mut v = 0;
                (GetMonitorBrightness(*m, &mut 0, &mut v, &mut 0) != 0)
                    .then(|| (v.clamp(*min, *max) - min) as f32 / (max - min) as f32)
            },
        }
    }
    pub fn set(&self, level: f32) -> Result<()> {
        unsafe {
            match self {
                Self::External(m, min, max) => {
                    let v = min + (level * (max - min) as f32).round() as u32;
                    if SetMonitorBrightness(*m, v) == 0 {
                        return Err(Error::from_thread());
                    }
                }
                Self::Internal(wmi) => {
                    let path = query(
                        wmi,
                        "SELECT * FROM WmiMonitorBrightnessMethods WHERE Active=TRUE",
                        w!("__RELPATH"),
                    )?;
                    let mut class = None;
                    wmi.GetObject(
                        &BSTR::from("WmiMonitorBrightnessMethods"),
                        Default::default(),
                        None,
                        Some(&mut class),
                        None,
                    )?;
                    let mut inputs = None;
                    class
                        .ok_or_else(|| Error::from_hresult(E_FAIL))?
                        .GetMethod(w!("WmiSetBrightness"), 0, &mut inputs, std::ptr::null_mut())?;
                    let args = inputs
                        .ok_or_else(|| Error::from_hresult(E_FAIL))?
                        .SpawnInstance(0)?;
                    args.Put(w!("Timeout"), 0, &VARIANT::from(0i32), 0)?;
                    args.Put(
                        w!("Brightness"),
                        0,
                        &VARIANT::from((level * 100.).round() as u8),
                        0,
                    )?;
                    let mut out = None;
                    wmi.ExecMethod(
                        &BSTR::try_from(&path)?,
                        &BSTR::from("WmiSetBrightness"),
                        Default::default(),
                        None,
                        &args,
                        Some(&mut out),
                        None,
                    )?;
                    if let Some(out) = out {
                        let mut status = VARIANT::default();
                        out.Get(w!("ReturnValue"), 0, &mut status, None, None)?;
                        if u32::try_from(&status)? != 0 {
                            return Err(Error::from_hresult(E_FAIL));
                        }
                    }
                }
            }
            Ok(())
        }
    }
}

impl Drop for Brightness {
    fn drop(&mut self) {
        if let Self::External(m, ..) = self {
            unsafe {
                let _ = DestroyPhysicalMonitor(*m);
            }
        }
    }
}
