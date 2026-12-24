//! macOS (2.50.2): what Core Audio knows of a device and cpal does not say: whether it is a TV or
//! a monitor, which stays at one sample rate (`audio::steady_rate_of()`).

use objc2_core_audio::{
    kAudioDevicePropertyTransportType, kAudioDeviceTransportTypeDisplayPort, kAudioDeviceTransportTypeHDMI,
    kAudioHardwarePropertyTranslateUIDToDevice, kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal,
    kAudioObjectSystemObject, AudioObjectGetPropertyData, AudioObjectID, AudioObjectPropertyAddress,
    AudioObjectPropertySelector,
};
use objc2_core_foundation::CFString;
use std::ffi::c_void;
use std::ptr::NonNull;

/// The value of a property that is one 32-bit number (None: the object does not have it).
/// `qualifier`: the string the property is asked with, if it takes one.
fn number(object: AudioObjectID, selector: AudioObjectPropertySelector, qualifier: Option<&CFString>) -> Option<u32> {
    let address = AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain,
    };
    // Core Audio takes the string's reference by its address
    let string: *const CFString = qualifier.map_or(std::ptr::null(), |q| q);
    let (q_size, q_data) = match qualifier {
        Some(_) => (size_of::<*const CFString>() as u32, (&raw const string).cast::<c_void>()),
        None => (0, std::ptr::null()),
    };
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: every pointer is to a local value that outlives the call, `size` is the size of
    // `value`, and the qualifier is the address of a CFString reference, as both properties need.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(&address),
            q_size,
            q_data,
            NonNull::from(&mut size),
            NonNull::from(&mut value).cast(),
        )
    };
    (status == 0 && size as usize == size_of::<u32>()).then_some(value)
}

/// Whether the device is a TV or a monitor: connected by HDMI or DisplayPort (a USB-C adapter's
/// HDMI socket counts as one of the two).
pub fn is_screen(device: &cpal::Device) -> bool {
    use cpal::traits::DeviceTrait;
    let Ok(id) = device.id() else { return false };
    let uid = CFString::from_str(id.id());
    let system = kAudioObjectSystemObject as AudioObjectID;
    let object = number(system, kAudioHardwarePropertyTranslateUIDToDevice, Some(&uid)).filter(|o| *o != 0);
    let transport = object.and_then(|o| number(o, kAudioDevicePropertyTransportType, None));
    transport.is_some_and(|t| t == kAudioDeviceTransportTypeHDMI || t == kAudioDeviceTransportTypeDisplayPort)
}

#[cfg(test)]
mod tests {
    use cpal::traits::HostTrait;

    /// Every device of this Mac can be asked, and one that isn't there is no TV.
    #[test]
    fn every_device_can_be_asked_for_its_connection() {
        for d in cpal::default_host().output_devices().into_iter().flatten() {
            let _ = super::is_screen(&d);
        }
        let uid = objc2_core_foundation::CFString::from_str("no-such-device");
        let system = objc2_core_audio::kAudioObjectSystemObject as u32;
        let found = super::number(system, objc2_core_audio::kAudioHardwarePropertyTranslateUIDToDevice, Some(&uid));
        assert!(matches!(found, None | Some(0)), "{found:?}");
    }
}
