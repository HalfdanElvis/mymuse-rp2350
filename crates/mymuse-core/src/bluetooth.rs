use alloc::{format, string::String, vec, vec::Vec};

pub type Address = [u8; 6];

#[derive(Debug, PartialEq, Eq)]
pub enum BluetoothCommand {
    Scan,
    Connect(Address),
    SetTone(bool),
    Disconnect,
}

pub enum BluetoothEvent {
    Device(Address, String),
    ScanComplete,
    Connected,
    ToneChanged(bool),
    Disconnected,
    Failed(u8),
}

#[derive(Default)]
pub struct BluetoothMenu {
    devices: Vec<(Address, String)>,
    status: Status,
    connected: Option<bool>,
    error: Option<u8>,
}

#[derive(Default)]
enum Status {
    #[default]
    Idle,
    Scanning,
    Connecting,
    Connected(bool),
    ChangingTone,
    Disconnecting,
}

impl BluetoothMenu {
    pub fn title(&self) -> String {
        if let Some(code) = self.error {
            return format!("Bluetooth - Error 0x{code:02X}");
        }
        match self.status {
            Status::Idle => "Bluetooth".into(),
            Status::Scanning => "Bluetooth - Scanning".into(),
            Status::Connecting => "Bluetooth - Connecting".into(),
            Status::Connected(false) => "Bluetooth - Connected".into(),
            Status::Connected(true) => "Bluetooth - Playing tone".into(),
            Status::ChangingTone => "Bluetooth - Updating tone".into(),
            Status::Disconnecting => "Bluetooth - Disconnecting".into(),
        }
    }

    pub fn items(&self) -> Vec<String> {
        match self.status {
            Status::Idle => {
                let mut items = vec!["Scan for devices".into()];
                items.extend(self.devices.iter().map(|(address, name)| {
                    let [a, b, c, d, e, f] = *address;
                    format!("{name} ({a:02X}:{b:02X}:{c:02X}:{d:02X}:{e:02X}:{f:02X})")
                }));
                items
            }
            Status::Connected(playing) => vec![
                if playing {
                    "Pause test tone"
                } else {
                    "Play test tone"
                }
                .into(),
                "Disconnect".into(),
            ],
            _ => Vec::new(),
        }
    }

    pub fn select(&mut self, index: usize) -> Option<BluetoothCommand> {
        let command = match (&self.status, index) {
            (Status::Idle, 0) => {
                self.devices.clear();
                self.status = Status::Scanning;
                BluetoothCommand::Scan
            }
            (Status::Idle, index) => {
                let address = self.devices.get(index - 1)?.0;
                self.status = Status::Connecting;
                BluetoothCommand::Connect(address)
            }
            (Status::Connected(playing), 0) => {
                let enable = !playing;
                self.status = Status::ChangingTone;
                BluetoothCommand::SetTone(enable)
            }
            (Status::Connected(_), 1) => {
                self.status = Status::Disconnecting;
                BluetoothCommand::Disconnect
            }
            _ => return None,
        };
        self.error = None;
        Some(command)
    }

    pub fn update(&mut self, event: BluetoothEvent) {
        match (event, &self.status) {
            (BluetoothEvent::Device(address, name), Status::Scanning) => {
                if let Some((_, known_name)) =
                    self.devices.iter_mut().find(|device| device.0 == address)
                {
                    if !name.is_empty() {
                        *known_name = name;
                    }
                } else if self.devices.len() < 32 {
                    self.devices.push((
                        address,
                        if name.is_empty() {
                            "Unnamed device".into()
                        } else {
                            name
                        },
                    ));
                }
            }
            (BluetoothEvent::ScanComplete, Status::Scanning) => self.status = Status::Idle,
            (BluetoothEvent::Connected, Status::Connecting) => {
                self.connected = Some(false);
                self.status = Status::Connected(false);
            }
            (BluetoothEvent::ToneChanged(playing), Status::ChangingTone | Status::Connected(_)) => {
                self.connected = Some(playing);
                self.status = Status::Connected(playing);
            }
            (
                BluetoothEvent::Disconnected,
                Status::Connecting
                | Status::Connected(_)
                | Status::ChangingTone
                | Status::Disconnecting,
            ) => {
                self.connected = None;
                self.status = Status::Idle;
            }
            (BluetoothEvent::Failed(code), _) => {
                self.error = Some(code);
                self.status = self.connected.map_or(Status::Idle, Status::Connected);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_device_by_address_then_controls_tone() {
        let mut menu = BluetoothMenu::default();
        assert_eq!(menu.select(0), Some(BluetoothCommand::Scan));
        let address = [1, 2, 3, 4, 5, 6];
        menu.update(BluetoothEvent::Device(address, "Headphones".into()));
        menu.update(BluetoothEvent::Device(address, String::new()));
        menu.update(BluetoothEvent::ScanComplete);
        assert_eq!(menu.items().len(), 2);
        assert_eq!(menu.select(1), Some(BluetoothCommand::Connect(address)));
        menu.update(BluetoothEvent::Connected);
        assert_eq!(menu.select(0), Some(BluetoothCommand::SetTone(true)));
        menu.update(BluetoothEvent::ToneChanged(true));
        assert_eq!(menu.select(0), Some(BluetoothCommand::SetTone(false)));
        menu.update(BluetoothEvent::ToneChanged(false));
        assert_eq!(menu.select(1), Some(BluetoothCommand::Disconnect));
        menu.update(BluetoothEvent::Disconnected);
        assert_eq!(menu.items()[0], "Scan for devices");
    }
}
