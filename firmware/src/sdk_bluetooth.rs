use alloc::{string::String, vec::Vec};
use mymuse_core::bluetooth::{Address, BluetoothCommand, BluetoothEvent, REMEMBERED_LIMIT};

const RECORD_SIZE: usize = 70;
const CAPACITY: usize = 1 + REMEMBERED_LIMIT * RECORD_SIZE;
use mymuse_core::nav::NavState;

unsafe extern "C" {
    pub fn sdk_system_hz() -> u32;
    pub fn sdk_peripheral_hz() -> u32;
    fn sdk_time_us() -> u64;
    fn sdk_sleep_us(us: u32);
    fn mymuse_bt_init() -> bool;
    fn mymuse_bt_command(kind: u8, address: *const u8) -> u8;
    fn mymuse_bt_ready() -> bool;
    fn mymuse_bt_event(event: *mut Event) -> bool;
    fn mymuse_bt_read_saved(data: *mut u8, capacity: usize) -> i32;
    fn mymuse_bt_write_saved(data: *const u8, size: usize) -> i32;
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

pub struct Bluetooth {
    startup_devices: alloc::vec::IntoIter<Address>,
    startup_connecting: bool,
}

impl Bluetooth {
    pub fn initialize() -> Option<Self> {
        unsafe { mymuse_bt_init() }.then(|| Self {
            startup_devices: Vec::new().into_iter(),
            startup_connecting: false,
        })
    }

    pub fn load_remembered(&mut self) -> Vec<(Address, String)> {
        let mut data = [0; CAPACITY];
        let size = unsafe { mymuse_bt_read_saved(data.as_mut_ptr(), data.len()) };
        if size < 1
            || size as usize > data.len()
            || data[0] != 1
            || (size as usize - 1) % RECORD_SIZE != 0
        {
            return Vec::new();
        }
        let devices: Vec<_> = data[1..size as usize]
            .chunks_exact(RECORD_SIZE)
            .map(|record| {
                let address = record[..6].try_into().unwrap();
                let name = &record[6..];
                let length = name
                    .iter()
                    .position(|&byte| byte == 0)
                    .unwrap_or(name.len());
                (
                    address,
                    String::from_utf8_lossy(&name[..length]).into_owned(),
                )
            })
            .collect();
        self.startup_devices = devices
            .iter()
            .map(|(address, _)| *address)
            .collect::<Vec<_>>()
            .into_iter();
        devices
    }

    fn save_remembered(devices: &[(Address, String)]) {
        let mut data = [0; CAPACITY];
        data[0] = 1;
        for ((address, name), record) in devices.iter().zip(data[1..].chunks_exact_mut(RECORD_SIZE))
        {
            record[..6].copy_from_slice(address);
            let mut length = name.len().min(RECORD_SIZE - 6);
            while !name.is_char_boundary(length) {
                length -= 1;
            }
            record[6..6 + length].copy_from_slice(&name.as_bytes()[..length]);
        }
        let size = 1 + devices.len().min(REMEMBERED_LIMIT) * RECORD_SIZE;
        if unsafe { mymuse_bt_write_saved(data.as_ptr(), size) } != 0 {
            use core::fmt::Write;
            let _ = writeln!(SdkSerial, "Bluetooth: could not save remembered devices");
        }
    }

    pub fn service(&mut self, nav: &mut NavState, allow_startup_reconnect: bool) -> bool {
        let mut changed = false;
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
                3 => BluetoothEvent::Connected(event.address),
                4 => BluetoothEvent::ToneChanged(event.code != 0),
                5 => BluetoothEvent::Disconnected,
                6 => BluetoothEvent::Failed(event.code),
                _ => continue,
            };
            match event {
                BluetoothEvent::Connected(_) => {
                    self.startup_connecting = false;
                    self.startup_devices = Vec::new().into_iter();
                }
                BluetoothEvent::Failed(_) | BluetoothEvent::Disconnected => {
                    self.startup_connecting = false;
                }
                _ => {}
            }
            nav.update_bluetooth(event);
            changed = true;
        }
        let manual_command = nav.take_bluetooth_command();
        if manual_command.is_some() {
            self.startup_devices = Vec::new().into_iter();
        }
        let command = manual_command.or_else(|| {
            if !allow_startup_reconnect || self.startup_connecting || !unsafe { mymuse_bt_ready() }
            {
                return None;
            }
            let address = self.startup_devices.next()?;
            let command = nav.connect_saved_bluetooth(address)?;
            self.startup_connecting = true;
            changed = true;
            Some(command)
        });
        if let Some(command) = command {
            let (kind, address) = match command {
                BluetoothCommand::Scan => (1, [0; 6]),
                BluetoothCommand::Connect(address) => (2, address),
                BluetoothCommand::SetTone(true) => (3, [0; 6]),
                BluetoothCommand::SetTone(false) => (4, [0; 6]),
                BluetoothCommand::Disconnect => (5, [0; 6]),
            };
            let status = unsafe { mymuse_bt_command(kind, address.as_ptr()) };
            if status != 0 {
                self.startup_connecting = false;
                nav.update_bluetooth(BluetoothEvent::Failed(status));
                changed = true;
            }
        }

        if let Some(devices) = nav
            .bluetooth
            .as_mut()
            .and_then(|menu| menu.take_remembered_change())
        {
            Self::save_remembered(devices);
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
