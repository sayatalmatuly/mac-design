use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use windows::{
    Devices::Bluetooth::Advertisement::*, Foundation::TypedEventHandler,
    Storage::Streams::DataReader, core::Result,
};

pub struct Scan {
    watcher: BluetoothLEAdvertisementWatcher,
    token: i64,
    started: Instant,
    best: Arc<Mutex<Option<(i16, Reading)>>>,
}

impl Scan {
    pub fn start() -> Result<Self> {
        let watcher = BluetoothLEAdvertisementWatcher::new()?;
        let best = Arc::new(Mutex::new(None::<(i16, Reading)>));
        let slot = best.clone();
        let token = watcher.Received(&TypedEventHandler::<
            BluetoothLEAdvertisementWatcher,
            BluetoothLEAdvertisementReceivedEventArgs,
        >::new(move |_, args| {
            let event = args.ok()?;
            let rssi = event.RawSignalStrengthInDBm()?;
            if !(-75..0).contains(&rssi) {
                return Ok(());
            }
            for item in event
                .Advertisement()?
                .GetManufacturerDataByCompanyId(0x004c)?
            {
                let buffer = item.Data()?;
                if buffer.Length()? != 27 {
                    continue;
                }
                let mut bytes = [0; 27];
                DataReader::FromBuffer(&buffer)?.ReadBytes(&mut bytes)?;
                if let Some(reading) = decode(&bytes) {
                    let mut best = slot.lock().unwrap();
                    if best.is_none_or(|(peak, _)| rssi >= peak) {
                        *best = Some((rssi, reading));
                    }
                }
            }
            Ok(())
        }))?;
        let scan = Self {
            watcher,
            token,
            started: Instant::now(),
            best,
        };
        scan.watcher.Start()?;
        Ok(scan)
    }

    pub fn poll(&self) -> Result<(Option<Reading>, bool)> {
        if self.watcher.Status()? != BluetoothLEAdvertisementWatcherStatus::Started {
            return Err(windows::core::Error::from_hresult(
                windows::Win32::Foundation::E_FAIL,
            ));
        }
        Ok((
            self.best.lock().unwrap().map(|(_, reading)| reading),
            self.started.elapsed() >= Duration::from_secs(20),
        ))
    }
}

impl Drop for Scan {
    fn drop(&mut self) {
        let _ = self.watcher.RemoveReceived(self.token);
        let _ = self.watcher.Stop();
    }
}

pub type Reading = (&'static str, [u8; 3]);

// Apple proximity pairing (0x07). The advertising earbud determines channel order.
pub fn decode(data: &[u8]) -> Option<Reading> {
    if data.len() != 27 || data[..2] != [7, 25] || data[4] != 0x20 {
        return None;
    }
    let model = match data[3] {
        2 => "AirPods",
        0x0f => "AirPods 2",
        0x13 => "AirPods 3",
        0x0e => "AirPods Pro",
        0x14 | 0x24 => "AirPods Pro 2",
        _ => return None,
    };
    let mut levels = [data[6] >> 4, data[6] & 15, data[7] & 15];
    if data[5] & 0x20 != 0 {
        levels.swap(0, 1);
    }
    (levels != [15; 3] && levels.iter().all(|&v| v <= 10 || v == 15)).then_some((model, levels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_order_and_unknown_case() {
        let mut data = [0; 27];
        data[..8].copy_from_slice(&[7, 25, 1, 14, 32, 32, 0xa4, 0x1f]);
        assert_eq!(decode(&data), Some(("AirPods Pro", [4, 10, 15])));
        data[5] = 0;
        data[7] = 8;
        assert_eq!(decode(&data), Some(("AirPods Pro", [10, 4, 8])));
        assert_eq!(decode(&data[..7]), None);
        data[3] = 0xff;
        assert_eq!(decode(&data), None);
        data[3] = 14;
        data[6] = 0xb0;
        assert_eq!(decode(&data), None);
        data[0] = 6;
        assert_eq!(decode(&data), None);
    }
}
