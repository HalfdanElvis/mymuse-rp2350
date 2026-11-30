use mymuse_core::bluetooth::{BluetoothCommand, BluetoothEvent};
use mymuse_core::nav::NavState;

unsafe extern "C" {
    pub fn sdk_system_hz() -> u32;
    pub fn sdk_peripheral_hz() -> u32;
    fn sdk_time_us() -> u64;
    fn sdk_sleep_us(us: u32);
    fn mymuse_bt_init() -> bool;
    fn mymuse_bt_command(kind: u8, address: *const u8) -> u8;
    fn mymuse_bt_event(event: *mut Event) -> bool;
}

#[derive(Clone, Copy)]
pub struct SdkDelay;

impl embedded_hal::delay::DelayNs for SdkDelay {
    fn delay_ns(&mut self, ns: u32) {
        unsafe { sdk_sleep_us(ns.div_ceil(1_000)) };
    }
}

pub fn now_ms(_: &SdkDelay) -> u64 {
    unsafe { sdk_time_us() / 1_000 }
}

#[repr(C)]
struct Event {
    kind: u8,
    code: u8,
    address: [u8; 6],
    name: [u8; 64],
}

pub struct Bluetooth;

impl Bluetooth {
    pub fn initialize() -> Option<Self> {
        unsafe { mymuse_bt_init() }.then_some(Self)
    }

    pub fn service(&mut self, nav: &mut NavState) -> bool {
        let mut changed = false;
        if let Some(command) = nav.take_bluetooth_command() {
            let (kind, address) = match command {
                BluetoothCommand::Scan => (1, [0; 6]),
                BluetoothCommand::Connect(address) => (2, address),
                BluetoothCommand::SetTone(true) => (3, [0; 6]),
                BluetoothCommand::SetTone(false) => (4, [0; 6]),
                BluetoothCommand::Disconnect => (5, [0; 6]),
            };
            let status = unsafe { mymuse_bt_command(kind, address.as_ptr()) };
            if status != 0 {
                nav.update_bluetooth(BluetoothEvent::Failed(status));
                changed = true;
            }
        }

        let mut event = Event {
            kind: 0,
            code: 0,
            address: [0; 6],
            name: [0; 64],
        };
        while unsafe { mymuse_bt_event(&mut event) } {
            let event = match event.kind {
                1 => {
                    let len = event
                        .name
                        .iter()
                        .position(|&byte| byte == 0)
                        .unwrap_or(event.name.len());
                    BluetoothEvent::Device(
                        event.address,
                        alloc::string::String::from_utf8_lossy(&event.name[..len]).into_owned(),
                    )
                }
                2 => BluetoothEvent::ScanComplete,
                3 => BluetoothEvent::Connected,
                4 => BluetoothEvent::ToneChanged(event.code != 0),
                5 => BluetoothEvent::Disconnected,
                6 => BluetoothEvent::Failed(event.code),
                _ => continue,
            };
            nav.update_bluetooth(event);
            changed = true;
        }
        changed
    }
}

pub struct SdkSerial;

impl core::fmt::Write for SdkSerial {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        unsafe extern "C" {
            fn sdk_log(text: *const u8, len: usize);
        }
        unsafe { sdk_log(text.as_ptr(), text.len()) };
        Ok(())
    }
}
