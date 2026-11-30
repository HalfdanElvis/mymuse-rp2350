use alloc::{format, string::String, vec, vec::Vec};

pub type Address = [u8; 6];
pub const REMEMBERED_LIMIT: usize = 8;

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
    Connected(Address),
    ToneChanged(bool),
    Disconnected,
    Failed(u8),
}

#[derive(Default)]
pub struct BluetoothMenu {
    devices: Vec<(Address, String)>,
    remembered: Vec<(Address, String)>,
    remembered_changed: bool,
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
    pub fn is_connected(&self) -> bool {
        self.connected.is_some()
    }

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
                items.extend(self.available().map(|(address, name, remembered)| {
                    let [a, b, c, d, e, f] = *address;
                    let label = if remembered { "Saved: " } else { "" };
                    format!("{label}{name} ({a:02X}:{b:02X}:{c:02X}:{d:02X}:{e:02X}:{f:02X})")
                }));
                items
            }
            Status::Scanning => vec!["Scanning…".into()],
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
                let address = *self.available().nth(index - 1)?.0;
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

    pub fn connect_saved(&mut self, address: Address) -> Option<BluetoothCommand> {
        if !matches!(self.status, Status::Idle)
            || !self.remembered.iter().any(|(saved, _)| *saved == address)
        {
            return None;
        }
        self.error = None;
        self.status = Status::Connecting;
        Some(BluetoothCommand::Connect(address))
    }

    pub fn restore_remembered(&mut self, devices: Vec<(Address, String)>) {
        self.remembered = devices.into_iter().take(REMEMBERED_LIMIT).collect();
        self.remembered_changed = false;
    }

    pub fn take_remembered_change(&mut self) -> Option<&[(Address, String)]> {
        core::mem::take(&mut self.remembered_changed).then_some(&self.remembered)
    }

    fn available(&self) -> impl Iterator<Item = (&Address, &String, bool)> {
        self.remembered
            .iter()
            .map(|(address, name)| (address, name, true))
            .chain(
                self.devices
                    .iter()
                    .filter(|(address, _)| {
                        !self.remembered.iter().any(|(saved, _)| saved == address)
                    })
                    .map(|(address, name)| (address, name, false)),
            )
    }

    fn remember(&mut self, address: Address) {
        let known = self
            .remembered
            .iter()
            .position(|(saved, _)| *saved == address);
        let name = self
            .devices
            .iter()
            .find(|(found, _)| *found == address)
            .map(|(_, name)| name)
            .filter(|name| name.as_str() != "Unnamed device")
            .or_else(|| known.map(|index| &self.remembered[index].1))
            .cloned()
            .unwrap_or_else(|| "Unnamed device".into());
        if known == Some(0) && self.remembered[0].1 == name {
            return;
        }
        if let Some(index) = known {
            self.remembered.remove(index);
        }
        self.remembered.insert(0, (address, name));
        self.remembered.truncate(REMEMBERED_LIMIT);
        self.remembered_changed = true;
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
            (BluetoothEvent::Connected(address), Status::Idle | Status::Connecting) => {
                self.remember(address);
                self.error = None;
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
            (BluetoothEvent::Failed(code), status) if !matches!(status, Status::Connected(_)) => {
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
    fn accepts_a_real_connection_after_a_rejected_request() {
        let mut menu = BluetoothMenu::default();
        let address = [1; 6];
        menu.restore_remembered(vec![(address, "Headphones".into())]);
        menu.connect_saved(address);
        menu.update(BluetoothEvent::Failed(0x0c));
        menu.update(BluetoothEvent::Connected(address));
        assert!(menu.is_connected());
        assert_eq!(menu.title(), "Bluetooth - Connected");
    }

    #[test]
    fn scan_cannot_restart_until_completion() {
        let mut menu = BluetoothMenu::default();
        assert_eq!(menu.select(0), Some(BluetoothCommand::Scan));
        assert_eq!(menu.items()[0], "Scanning…");
        assert_eq!(menu.select(0), None);
        menu.update(BluetoothEvent::ScanComplete);
        assert_eq!(menu.select(0), Some(BluetoothCommand::Scan));
    }

    #[test]
    fn startup_can_try_the_next_saved_device_after_failure() {
        let mut menu = BluetoothMenu::default();
        let first = [1; 6];
        let second = [2; 6];
        menu.restore_remembered(vec![(first, "First".into()), (second, "Second".into())]);
        assert_eq!(
            menu.connect_saved(first),
            Some(BluetoothCommand::Connect(first))
        );
        assert_eq!(menu.connect_saved(second), None);
        menu.update(BluetoothEvent::Failed(4));
        assert_eq!(
            menu.connect_saved(second),
            Some(BluetoothCommand::Connect(second))
        );
        menu.update(BluetoothEvent::Connected(second));
        assert_eq!(menu.connect_saved(first), None);
    }

    #[test]
    fn remembers_only_successful_connections_and_deduplicates_scan_results() {
        let mut menu = BluetoothMenu::default();
        let address = [1, 2, 3, 4, 5, 6];
        menu.select(0);
        menu.update(BluetoothEvent::Device(address, "Headphones".into()));
        menu.update(BluetoothEvent::ScanComplete);
        menu.select(1);
        menu.update(BluetoothEvent::Failed(4));
        assert!(menu.take_remembered_change().is_none());
        menu.select(1);
        menu.update(BluetoothEvent::Connected(address));
        let saved = menu.take_remembered_change().unwrap().to_vec();

        let mut reopened = BluetoothMenu::default();
        reopened.restore_remembered(saved);
        assert!(reopened.items()[1].starts_with("Saved: Headphones"));
        reopened.select(0);
        reopened.update(BluetoothEvent::Device(address, "Headphones".into()));
        reopened.update(BluetoothEvent::ScanComplete);
        assert_eq!(reopened.items().len(), 2);
        assert_eq!(reopened.select(1), Some(BluetoothCommand::Connect(address)));
    }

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
        menu.update(BluetoothEvent::Connected(address));
        assert_eq!(menu.select(0), Some(BluetoothCommand::SetTone(true)));
        menu.update(BluetoothEvent::ToneChanged(true));
        assert_eq!(menu.select(0), Some(BluetoothCommand::SetTone(false)));
        menu.update(BluetoothEvent::ToneChanged(false));
        assert_eq!(menu.select(1), Some(BluetoothCommand::Disconnect));
        menu.update(BluetoothEvent::Disconnected);
        assert_eq!(menu.items()[0], "Scan for devices");
    }
}
