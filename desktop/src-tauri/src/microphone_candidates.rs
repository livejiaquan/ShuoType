//! Read transport metadata BEFORE asking CPAL for stream formats (which can open a HAL unit).
//! CPAL 0.16 exposes names but not CoreAudio IDs. Ambiguous names fail closed.

use crate::microphone_ranking::{MicDevice, MicKind};

/// One CoreAudio device read from metadata only: (name, has input streams, transport type).
type Entry = (String, bool, Option<u32>);

/// Physical wired inputs whose name is unambiguous (safe to open for a level probe).
pub fn safe_names() -> Vec<String> {
    inventory()
        .map(|devices| {
            let flags: Vec<_> = devices
                .into_iter()
                .map(|(name, input, transport)| (name, input && wired_transport(transport)))
                .collect();
            unambiguous_safe_names(&flags)
        })
        .unwrap_or_default()
}

/// Every input device name, without opening any device. CPAL's `input_devices()` probes
/// each device's stream formats, which can wake a nearby iPhone (Continuity microphone).
pub fn input_names() -> Vec<String> {
    let mut names: Vec<String> = input_devices()
        .unwrap_or_default()
        .into_iter()
        .map(|device| device.name)
        .collect();
    // 只去掉相鄰的重複（維持原本行為）。
    names.dedup();
    names
}

/// 目前接上、有輸入串流的裝置與類型（給麥克風排名）；只讀 metadata，不開裝置。
/// 名稱讀不到時整份放棄（回 None），不猜身分。
pub fn input_devices() -> Option<Vec<MicDevice>> {
    inventory().map(|devices| devices_of(&devices))
}

/// 裝置名稱與是否有輸入串流，依 CoreAudio 列舉順序。
pub type InputFlagList = Vec<(String, bool)>;

/// 每個 CoreAudio 裝置（依系統列舉順序）的名稱與是否有輸入串流；只讀 metadata，不開裝置。
/// CPAL 的 `devices()` 以同一個屬性、同一順序列舉，呼叫端可據此對位。
pub fn input_flags() -> Option<InputFlagList> {
    inventory().map(|devices| flags_of(&devices))
}

/// `input_devices` 與 `input_flags` 一次列舉同時取得（開麥前用，錄音執行緒不必再列舉）。
pub fn input_devices_and_flags() -> (Option<Vec<MicDevice>>, Option<InputFlagList>) {
    match inventory() {
        Some(devices) => (Some(devices_of(&devices)), Some(flags_of(&devices))),
        None => (None, None),
    }
}

fn devices_of(devices: &[Entry]) -> Vec<MicDevice> {
    devices
        .iter()
        .filter(|(name, input, _)| *input && !name.is_empty())
        .map(|(name, _, transport)| MicDevice {
            name: name.clone(),
            kind: kind_of(*transport),
        })
        .collect()
}

fn flags_of(devices: &[Entry]) -> InputFlagList {
    devices
        .iter()
        .map(|(name, input, _)| (name.clone(), *input))
        .collect()
}

#[cfg(target_os = "macos")]
fn inventory() -> Option<Vec<Entry>> {
    use core_foundation::{
        base::TCFType,
        string::{CFString, CFStringRef},
    };
    use objc2_core_audio::*;
    use std::{ffi::c_void, ptr::NonNull};

    fn address(selector: u32) -> AudioObjectPropertyAddress {
        AudioObjectPropertyAddress {
            mSelector: selector,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain,
        }
    }
    fn read<T: Copy>(id: u32, selector: u32, mut value: T) -> Option<T> {
        let mut size = std::mem::size_of::<T>() as u32;
        let status = unsafe {
            AudioObjectGetPropertyData(
                id,
                NonNull::from(&mut address(selector)),
                0,
                std::ptr::null(),
                NonNull::from(&mut size),
                NonNull::from(&mut value).cast::<c_void>(),
            )
        };
        (status == 0 && size as usize == std::mem::size_of::<T>()).then_some(value)
    }
    let mut address = address(kAudioHardwarePropertyDevices);
    let mut size = 0;
    if unsafe {
        AudioObjectGetPropertyDataSize(
            kAudioObjectSystemObject as u32,
            NonNull::from(&mut address),
            0,
            std::ptr::null(),
            NonNull::from(&mut size),
        )
    } != 0
    {
        return None;
    }
    if !(size as usize).is_multiple_of(std::mem::size_of::<u32>()) {
        return None;
    }
    let mut ids = vec![0u32; size as usize / std::mem::size_of::<u32>()];
    if ids.is_empty() {
        return None;
    }
    let capacity = size;
    if unsafe {
        AudioObjectGetPropertyData(
            kAudioObjectSystemObject as u32,
            NonNull::from(&mut address),
            0,
            std::ptr::null(),
            NonNull::from(&mut size),
            NonNull::new(ids.as_mut_ptr()).unwrap().cast(),
        )
    } != 0
        || size > capacity
    {
        return None;
    }
    ids.truncate(size as usize / std::mem::size_of::<u32>());
    let devices: Option<Vec<_>> = ids
        .into_iter()
        .map(|id| {
            let name = read(
                id,
                kAudioObjectPropertyName,
                std::ptr::null() as CFStringRef,
            )?;
            if name.is_null() {
                return None;
            }
            // CoreAudio CF properties transfer ownership to the caller.
            let name = unsafe { CFString::wrap_under_create_rule(name) }.to_string();
            let transport = read(id, kAudioDevicePropertyTransportType, 0u32);
            let mut input_address = AudioObjectPropertyAddress {
                mSelector: kAudioDevicePropertyStreams,
                mScope: kAudioObjectPropertyScopeInput,
                mElement: kAudioObjectPropertyElementMain,
            };
            let mut input_size = 0;
            let has_input = unsafe {
                AudioObjectGetPropertyDataSize(
                    id,
                    NonNull::from(&mut input_address),
                    0,
                    std::ptr::null(),
                    NonNull::from(&mut input_size),
                )
            } == 0
                && input_size > 0;
            Some((name, has_input, transport))
        })
        .collect();
    // A missing name could conceal a same-named Bluetooth device. Do not guess identities.
    devices
}

/// Physical wired transports only. Aggregates/virtual/unknown devices can hide Bluetooth.
fn wired_transport(transport: Option<u32>) -> bool {
    let kind = kind_of(transport);
    kind == MicKind::BuiltIn || kind.is_wired_external()
}

/// `kAudioDeviceTransportTypeAutoAggregate`（'fgrp'）；objc2 只在已棄用模組提供。
#[cfg(target_os = "macos")]
const AUTO_AGGREGATE: u32 = 0x6667_7270;

/// CoreAudio transport type → 麥克風類型。讀不到的一律當「不明」。
#[cfg(target_os = "macos")]
pub fn kind_of(transport: Option<u32>) -> MicKind {
    use objc2_core_audio::*;
    let Some(t) = transport else {
        return MicKind::Unknown;
    };
    match t {
        t if t == kAudioDeviceTransportTypeBuiltIn => MicKind::BuiltIn,
        t if t == kAudioDeviceTransportTypeUSB => MicKind::Usb,
        t if t == kAudioDeviceTransportTypeThunderbolt => MicKind::Thunderbolt,
        t if t == kAudioDeviceTransportTypeFireWire => MicKind::FireWire,
        t if t == kAudioDeviceTransportTypePCI => MicKind::Pci,
        t if t == kAudioDeviceTransportTypeAVB => MicKind::Avb,
        t if t == kAudioDeviceTransportTypeHDMI => MicKind::Hdmi,
        t if t == kAudioDeviceTransportTypeDisplayPort => MicKind::DisplayPort,
        t if t == kAudioDeviceTransportTypeContinuityCaptureWired => MicKind::ContinuityWired,
        t if t == kAudioDeviceTransportTypeBluetooth
            || t == kAudioDeviceTransportTypeBluetoothLE =>
        {
            MicKind::Bluetooth
        }
        t if t == kAudioDeviceTransportTypeContinuityCaptureWireless => MicKind::ContinuityWireless,
        t if t == kAudioDeviceTransportTypeVirtual => MicKind::Virtual,
        t if t == kAudioDeviceTransportTypeAggregate || t == AUTO_AGGREGATE => MicKind::Aggregate,
        _ => MicKind::Unknown,
    }
}

#[cfg(not(target_os = "macos"))]
pub fn kind_of(_transport: Option<u32>) -> MicKind {
    MicKind::Unknown
}

/// 螢幕是否闔上（IORegistry 的 AppleClamshellState）。讀不到就當作打開，不因此跳過內建麥克風。
/// 直接呼叫 IOKit（微秒級），不像 `ioreg` 子程序會拖慢開麥。
#[cfg(target_os = "macos")]
pub fn clamshell_closed() -> bool {
    use core_foundation::{
        base::{CFType, CFTypeRef, TCFType},
        boolean::CFBoolean,
        string::{CFString, CFStringRef},
    };
    use std::ffi::{c_char, c_void};
    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        fn IOServiceMatching(name: *const c_char) -> *mut c_void;
        fn IOServiceGetMatchingService(main_port: u32, matching: *mut c_void) -> u32;
        fn IORegistryEntryCreateCFProperty(
            entry: u32,
            key: CFStringRef,
            allocator: *const c_void,
            options: u32,
        ) -> CFTypeRef;
        fn IOObjectRelease(object: u32) -> i32;
    }
    unsafe {
        let matching = IOServiceMatching(c"IOPMrootDomain".as_ptr());
        if matching.is_null() {
            return false;
        }
        // IOServiceGetMatchingService 會接手 matching 的參考。0 = kIOMainPortDefault。
        let service = IOServiceGetMatchingService(0, matching);
        if service == 0 {
            return false;
        }
        let key = CFString::from_static_string("AppleClamshellState");
        let value = IORegistryEntryCreateCFProperty(
            service,
            key.as_concrete_TypeRef(),
            std::ptr::null(),
            0,
        );
        IOObjectRelease(service);
        if value.is_null() {
            return false;
        }
        CFType::wrap_under_create_rule(value)
            .downcast::<CFBoolean>()
            .is_some_and(bool::from)
    }
}

#[cfg(not(target_os = "macos"))]
pub fn clamshell_closed() -> bool {
    false
}

fn unambiguous_safe_names(devices: &[(String, bool)]) -> Vec<String> {
    devices
        .iter()
        .filter(|(name, safe)| {
            *safe
                && !name.is_empty()
                && devices.iter().filter(|(other, _)| other == name).count() == 1
        })
        .map(|(name, _)| name.clone())
        .collect()
}

#[cfg(not(target_os = "macos"))]
fn inventory() -> Option<Vec<Entry>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "macos")]
    #[test]
    fn bluetooth_le_and_indirect_transports_are_rejected_before_stream_queries() {
        use objc2_core_audio::*;
        for transport in [
            kAudioDeviceTransportTypeBluetooth,
            kAudioDeviceTransportTypeBluetoothLE,
            kAudioDeviceTransportTypeAggregate,
            kAudioDeviceTransportTypeVirtual,
            kAudioDeviceTransportTypeUnknown,
        ] {
            assert!(!wired_transport(Some(transport)));
        }
        assert!(!wired_transport(None));
        assert!(wired_transport(Some(kAudioDeviceTransportTypeUSB)));
        assert!(wired_transport(Some(kAudioDeviceTransportTypeBuiltIn)));
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn transports_map_to_ranking_kinds() {
        use objc2_core_audio::*;
        assert_eq!(
            kind_of(Some(kAudioDeviceTransportTypeBuiltIn)),
            MicKind::BuiltIn
        );
        assert_eq!(kind_of(Some(kAudioDeviceTransportTypeUSB)), MicKind::Usb);
        assert_eq!(
            kind_of(Some(kAudioDeviceTransportTypeBluetoothLE)),
            MicKind::Bluetooth
        );
        assert_eq!(
            kind_of(Some(kAudioDeviceTransportTypeContinuityCaptureWireless)),
            MicKind::ContinuityWireless
        );
        assert_eq!(
            kind_of(Some(kAudioDeviceTransportTypeContinuityCaptureWired)),
            MicKind::ContinuityWired
        );
        assert_eq!(
            kind_of(Some(kAudioDeviceTransportTypeVirtual)),
            MicKind::Virtual
        );
        assert_eq!(kind_of(Some(AUTO_AGGREGATE)), MicKind::Aggregate);
        assert_eq!(kind_of(Some(0x1234)), MicKind::Unknown);
        assert_eq!(kind_of(None), MicKind::Unknown);
    }
    /// 實機：讀螢幕闔上狀態不應崩潰。`cargo test --lib -- --ignored clamshell_live --nocapture`
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn clamshell_live_reads_without_crashing() {
        println!("clamshell closed: {}", clamshell_closed());
        println!("{:?}", input_devices());
    }
    /// 實機：列出的名稱要與系統輸入裝置一致。`cargo test --lib -- --ignored lists_inputs_live --nocapture`
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn lists_inputs_live_without_opening_devices() {
        let names = input_names();
        println!("{names:?}");
        assert!(!names.is_empty());
    }
    #[test]
    fn unsafe_and_ambiguous_names_cannot_be_opened() {
        let devices = [
            ("Built-in", true),
            ("Bluetooth", false),
            ("USB", true),
            ("USB", false),
            ("", true),
        ];
        assert_eq!(
            unambiguous_safe_names(&devices.map(|(name, safe)| (name.into(), safe))),
            vec!["Built-in"]
        );
    }
}
