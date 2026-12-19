//! ASIO outputs on Windows (2.38), beside WASAPI.
//!
//! The ASIO drivers installed (`drivers()`, from the registry, so listing them never loads a
//! driver) are listed in Settings → Playback → Output device as "ASIO: <driver>"
//! (`audio::ASIO_PREFIX`).  A song chosen to play there goes through cpal's ASIO host
//! (`device()`), which hands the samples to the driver without the Windows mixer, at the rate the
//! engine asks for and in the one sample format the driver takes.  With bit-perfect playback the
//! engine plans the song against the rates the driver accepts (`Access::Asio`).
//!
//! ASIO loads one driver at a time for the whole process: `device()` finds a driver by loading
//! each installed one in turn and stops at a driver another stream holds, so the engine closes its
//! own output before it looks a driver up (`Engine::output_device()`).

use cpal::traits::{DeviceTrait, HostTrait};
use windows::core::{w, PWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ};

/// The names of the ASIO drivers installed: the subkeys of HKLM\SOFTWARE\ASIO, which is where the
/// ASIO SDK's own driver list reads them (the 64-bit view, as this app is 64-bit).
pub fn drivers() -> Vec<String> {
    let mut names = vec![];
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, w!("SOFTWARE\\ASIO"), Some(0), KEY_READ, &mut key) != ERROR_SUCCESS {
            return names;
        }
        for index in 0u32..256 {
            let mut buf = [0u16; 256];
            let mut len = buf.len() as u32;
            if RegEnumKeyExW(key, index, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None) != ERROR_SUCCESS {
                break;
            }
            let name = String::from_utf16_lossy(&buf[..len as usize]);
            if !name.trim().is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
        let _ = RegCloseKey(key);
    }
    names
}

/// cpal's device for the ASIO driver called `driver` (None: not installed, or it could not be
/// loaded, or another driver is loaded now).
pub fn device(driver: &str) -> Option<cpal::Device> {
    let host = cpal::host_from_id(cpal::HostId::Asio).ok()?;
    let found = host.output_devices().ok()?.find(|d| d.id().map(|i| i.id() == driver).unwrap_or(false));
    if found.is_none() {
        realhires::applog::warning("playback", &format!("The ASIO driver \"{driver}\" could not be loaded."));
    }
    found
}

/// Whether `device` is an ASIO driver's (cpal's ASIO host).
pub fn is_asio(device: &cpal::Device) -> bool {
    device.id().map(|i| i.host() == cpal::HostId::Asio).unwrap_or(false)
}
