//! Stub implementations of hardware traits used by the firmware.

use alloc::string::String;
use alloc::vec::Vec;

use embedded_hal::digital::InputPin;

use mymuse_core::app::{ArtContext, AudioState, InputAction, PlaybackIntent};
use mymuse_core::draw::DrawCmd;
use mymuse_core::library::AlbumArt;

use mymuse_hal::{ArtDecoder, AudioOutput, Display, InputSource, Storage};

// ---------------------------------------------------------------------------
// D-pad input
// ---------------------------------------------------------------------------

const DEBOUNCE_MS: u64 = 20;
const SELECT_HOLD_MS: u64 = 500;

#[derive(Default)]
struct ButtonState {
    pressed: bool,
    raw_pressed: bool,
    changed_ms: u64,
}

impl ButtonState {
    fn update(&mut self, pressed: bool, now_ms: u64) -> Option<bool> {
        if pressed != self.raw_pressed {
            self.raw_pressed = pressed;
            self.changed_ms = now_ms;
        }
        if pressed != self.pressed && now_ms.saturating_sub(self.changed_ms) >= DEBOUNCE_MS {
            self.pressed = pressed;
            return Some(pressed);
        }
        None
    }
}

pub struct Dpad<U, D, L, R, M> {
    up: U,
    down: D,
    left: L,
    right: R,
    mid: M,

    up_state: ButtonState,
    down_state: ButtonState,
    left_state: ButtonState,
    right_state: ButtonState,
    mid_state: ButtonState,
    mid_started_ms: Option<u64>,
    pending: [Option<InputAction>; 5],
}

impl<U, D, L, R, M> Dpad<U, D, L, R, M>
where
    U: InputPin,
    D: InputPin,
    L: InputPin,
    R: InputPin,
    M: InputPin,
{
    pub fn new(up: U, down: D, left: L, right: R, mid: M) -> Self {
        Self {
            up,
            down,
            left,
            right,
            mid,
            up_state: ButtonState::default(),
            down_state: ButtonState::default(),
            left_state: ButtonState::default(),
            right_state: ButtonState::default(),
            mid_state: ButtonState::default(),
            mid_started_ms: None,
            pending: [None; 5],
        }
    }
}

impl<U, D, L, R, M> InputSource for Dpad<U, D, L, R, M>
where
    U: InputPin,
    D: InputPin,
    L: InputPin,
    R: InputPin,
    M: InputPin,
{
    fn poll(&mut self, now_ms: u64) -> Option<InputAction> {
        if let Some(action) = self.pending.iter_mut().find_map(Option::take) {
            return Some(action);
        }

        // Buttons are wired active-low with pull-up inputs.
        let up = self
            .up_state
            .update(self.up.is_low().unwrap_or(false), now_ms);
        let down = self
            .down_state
            .update(self.down.is_low().unwrap_or(false), now_ms);
        let left = self
            .left_state
            .update(self.left.is_low().unwrap_or(false), now_ms);
        let right = self
            .right_state
            .update(self.right.is_low().unwrap_or(false), now_ms);
        let mid = self
            .mid_state
            .update(self.mid.is_low().unwrap_or(false), now_ms);

        if mid == Some(true) {
            self.mid_started_ms = Some(self.mid_state.changed_ms);
        }
        let center_action = if let Some(started_ms) = self.mid_started_ms {
            // Use the candidate release time so debounce does not turn a tap into a hold.
            let end_ms = if self.mid_state.raw_pressed {
                now_ms
            } else {
                self.mid_state.changed_ms
            };
            if end_ms.saturating_sub(started_ms) >= SELECT_HOLD_MS {
                self.mid_started_ms = None;
                Some(InputAction::TogglePause)
            } else if mid == Some(false) {
                self.mid_started_ms = None;
                Some(InputAction::Enter)
            } else {
                None
            }
        } else {
            None
        };

        let seek = |pressed, direction| {
            if pressed {
                InputAction::SeekStart(direction)
            } else {
                InputAction::SeekEnd(direction)
            }
        };

        self.pending = [
            (up == Some(true)).then_some(InputAction::Up),
            (down == Some(true)).then_some(InputAction::Down),
            left.map(|pressed| seek(pressed, -1)),
            right.map(|pressed| seek(pressed, 1)),
            center_action,
        ];
        self.pending.iter_mut().find_map(Option::take)
    }
}

// ---------------------------------------------------------------------------
// Audio
// ---------------------------------------------------------------------------

pub struct StubAudio;

impl AudioOutput for StubAudio {
    fn execute(&mut self, _intent: PlaybackIntent) {}

    fn state(&self) -> AudioState {
        AudioState::idle()
    }
}

// ---------------------------------------------------------------------------
// Display
// ---------------------------------------------------------------------------

pub struct StubDisplay {
    frame_count: u32,
}

impl StubDisplay {
    pub fn new() -> Self {
        Self { frame_count: 0 }
    }
}

impl Display for StubDisplay {
    fn present(&mut self, _cmds: &[DrawCmd], _art: &ArtContext<'_>) {
        self.frame_count = self.frame_count.saturating_add(1);
    }

    fn measure_text(&self, text: &str, size: u16) -> f32 {
        text.chars().count() as f32 * (size as f32 * 0.5)
    }
}

// ---------------------------------------------------------------------------
// Storage stub
// ---------------------------------------------------------------------------

pub struct StubStorage;

impl Storage for StubStorage {
    fn list_files(&mut self, _extensions: &[&str]) -> Result<Vec<(String, u32)>, ()> {
        Ok(Vec::new())
    }

    fn read_file(&mut self, _path: &str, _max_bytes: usize) -> Result<Vec<u8>, ()> {
        Err(())
    }

    fn read_at(&mut self, _path: &str, _offset: u32, _len: usize) -> Result<Vec<u8>, ()> {
        Err(())
    }

    fn write_file(&mut self, _path: &str, _data: &[u8]) -> Result<(), ()> {
        Err(())
    }

    fn exists(&mut self, _path: &str) -> bool {
        false
    }

    fn file_size(&mut self, _path: &str) -> Option<u32> {
        None
    }
}

// ---------------------------------------------------------------------------
// Art decoder stub
// ---------------------------------------------------------------------------

pub struct StubDecoder;

impl ArtDecoder for StubDecoder {
    fn decode(&mut self, _bytes: &[u8]) -> Result<AlbumArt, ()> {
        Err(())
    }
}
