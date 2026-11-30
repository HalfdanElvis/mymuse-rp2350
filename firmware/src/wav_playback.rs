use embedded_sdmmc::{BlockDevice, TimeSource};
use mymuse_core::app::{AudioState, PlaybackIntent};

use super::storage::{PlaybackFile, SdStorage};

unsafe extern "C" {
    fn mymuse_pcm_rate() -> u32;
    fn mymuse_pcm_prepare() -> bool;
    fn mymuse_pcm_start() -> bool;
    fn mymuse_pcm_finish();
    fn mymuse_pcm_failed() -> bool;
    fn mymuse_pcm_pause(pause: bool);
    fn mymuse_pcm_flush();
    fn mymuse_pcm_space() -> usize;
    fn mymuse_pcm_write(data: *const u8, size: usize, last: bool) -> bool;
    fn mymuse_pcm_take_underruns() -> u32;
    fn mymuse_pcm_position() -> u32;
}

struct Wav {
    start: u32,
    bytes: u32,
    rate: u32,
}

impl Wav {
    fn parse<D: BlockDevice, T: TimeSource>(
        file: &PlaybackFile<'_, D, T>,
    ) -> Result<Self, &'static str> {
        let mut header = [0; 12];
        if file.read(&mut header) != Ok(header.len())
            || &header[..4] != b"RIFF"
            || &header[8..] != b"WAVE"
        {
            return Err("Expected a RIFF/WAVE file");
        }
        let word = |bytes: &[u8]| u16::from_le_bytes(bytes.try_into().unwrap());
        let dword = |bytes: &[u8]| u32::from_le_bytes(bytes.try_into().unwrap());
        let end = dword(&header[4..8])
            .checked_add(8)
            .filter(|end| *end <= file.len())
            .ok_or("Truncated WAV")?;
        let mut offset = 12u32;
        let mut rate = None;
        let mut data = None;
        let seek_error = "Could not read WAV chunks";

        while offset.checked_add(8).is_some_and(|next| next <= end) {
            file.seek(offset).map_err(|_| seek_error)?;
            let mut chunk = [0; 8];
            if file.read(&mut chunk) != Ok(chunk.len()) {
                return Err(seek_error);
            }
            let start = offset + 8;
            let bytes = dword(&chunk[4..]);
            let chunk_end = start
                .checked_add(bytes)
                .filter(|next| *next <= end)
                .ok_or("Truncated WAV chunk")?;
            match &chunk[..4] {
                b"fmt " if rate.is_none() => {
                    let mut fmt = [0; 16];
                    if bytes < 16 || file.read(&mut fmt) != Ok(fmt.len()) {
                        return Err("Missing PCM format");
                    }
                    let sample_rate = dword(&fmt[4..8]);
                    if word(&fmt[..2]) != 1
                        || word(&fmt[2..4]) != 2
                        || word(&fmt[12..14]) != 4
                        || word(&fmt[14..]) != 16
                        || !matches!(sample_rate, 44_100 | 48_000)
                    {
                        return Err("Use 16-bit stereo PCM WAV at 44.1 or 48 kHz");
                    }
                    rate = Some(sample_rate);
                }
                b"data" if data.is_none() => data = Some((start, bytes)),
                _ => {}
            }
            if let (Some(rate), Some((start, bytes))) = (rate, data) {
                if bytes == 0 || bytes % 4 != 0 {
                    return Err("Invalid PCM data length");
                }
                file.seek(start).map_err(|_| seek_error)?;
                return Ok(Self { start, bytes, rate });
            }
            offset = chunk_end
                .checked_add(bytes % 2)
                .ok_or("Invalid WAV chunk size")?;
        }
        Err("Missing WAV format or audio data")
    }
}

struct Track<'a, D: BlockDevice, T: TimeSource> {
    file: PlaybackFile<'a, D, T>,
    wav: Wav,
    start_offset: u32,
    queued: u32,
    paused: bool,
    ended: bool,
}

pub struct WavPlayback<'a, D: BlockDevice, T: TimeSource> {
    storage: &'a SdStorage<D, T>,
    track: Option<Track<'a, D, T>>,
}

impl<'a, D: BlockDevice, T: TimeSource> WavPlayback<'a, D, T> {
    pub fn new(storage: &'a SdStorage<D, T>) -> Self {
        Self {
            storage,
            track: None,
        }
    }

    pub fn state(&self) -> AudioState {
        let Some(track) = &self.track else {
            return AudioState::idle();
        };
        let consumed = unsafe { mymuse_pcm_position() };
        let position = if track.ended {
            track.wav.bytes
        } else {
            track
                .start_offset
                .saturating_add(consumed)
                .min(track.wav.bytes)
        };
        let bytes_per_second = (track.wav.rate * 4) as f32;
        AudioState {
            position_secs: position as f32 / bytes_per_second,
            is_paused: track.paused,
            is_empty: position == track.wav.bytes,
            duration_secs: Some(track.wav.bytes as f32 / bytes_per_second),
        }
    }

    pub fn execute(&mut self, intent: PlaybackIntent) -> Result<(), &'static str> {
        match intent {
            PlaybackIntent::Play { path, from_secs } => {
                self.stop();
                let rate = unsafe { mymuse_pcm_rate() };
                if rate == 0 {
                    return Err("Connect Bluetooth headphones first");
                }
                let file = self
                    .storage
                    .open_playback(&path)
                    .map_err(|_| "Could not open SD track")?;
                let wav = Wav::parse(&file)?;
                if wav.rate != rate {
                    return Err(if rate == 48_000 {
                        "Headphones negotiated 48 kHz. Use a 48 kHz WAV."
                    } else {
                        "Headphones negotiated 44.1 kHz. Use a 44.1 kHz WAV."
                    });
                }
                if !unsafe { mymuse_pcm_prepare() } {
                    return Err("Bluetooth disconnected");
                }
                self.track = Some(Track {
                    file,
                    wav,
                    start_offset: 0,
                    queued: 0,
                    paused: false,
                    ended: false,
                });
                self.seek(from_secs)?;
                if !unsafe { mymuse_pcm_start() } {
                    return Err("Could not start Bluetooth stream");
                }
            }
            PlaybackIntent::Pause => {
                if let Some(track) = &mut self.track {
                    track.paused = true;
                    unsafe { mymuse_pcm_pause(true) };
                }
            }
            PlaybackIntent::Resume => {
                if let Some(track) = &mut self.track {
                    track.paused = false;
                    unsafe { mymuse_pcm_pause(false) };
                    if !unsafe { mymuse_pcm_start() } {
                        return Err("Could not resume Bluetooth stream");
                    }
                }
            }
            PlaybackIntent::SeekTo(seconds) => self.seek(seconds)?,
        }
        Ok(())
    }

    pub fn stop(&mut self) {
        if self.track.take().is_some() {
            unsafe { mymuse_pcm_finish() };
        }
    }

    fn seek(&mut self, seconds: f32) -> Result<(), &'static str> {
        let Some(track) = &mut self.track else {
            return Ok(());
        };
        if track.ended && !unsafe { mymuse_pcm_prepare() } {
            return Err("Bluetooth disconnected");
        }
        track.ended = false;
        unsafe { mymuse_pcm_flush() };
        let frames = ((seconds * track.wav.rate as f32) as u32).min(track.wav.bytes / 4);
        track.start_offset = frames * 4;
        track.queued = track.start_offset;
        track
            .file
            .seek(track.wav.start + track.queued)
            .map_err(|_| "SD seek failed")?;
        self.refill()?;
        let paused = self.track.as_ref().unwrap().paused;
        unsafe { mymuse_pcm_pause(paused) };
        Ok(())
    }

    pub fn take_underruns(&self) -> u32 {
        unsafe { mymuse_pcm_take_underruns() }
    }

    pub fn refill(&mut self) -> Result<(), &'static str> {
        let Some(track) = &mut self.track else {
            return Ok(());
        };
        if track.ended {
            return Ok(());
        }
        if unsafe { mymuse_pcm_failed() } {
            return Err("Headphones rejected the Bluetooth stream");
        }
        if unsafe { mymuse_pcm_rate() } == 0 {
            return Err("Bluetooth disconnected");
        }

        if track
            .start_offset
            .saturating_add(unsafe { mymuse_pcm_position() })
            >= track.wav.bytes
        {
            track.ended = true;
            unsafe { mymuse_pcm_finish() };
            return Ok(());
        }

        let mut bytes = [0u8; 1024];
        // Use a bounded snapshot of free space so refilling cannot starve the UI.
        let mut space = unsafe { mymuse_pcm_space() };
        while space >= 4 && track.queued < track.wav.bytes {
            let count = bytes
                .len()
                .min(space)
                .min((track.wav.bytes - track.queued) as usize);
            if track.file.read(&mut bytes[..count]) != Ok(count) {
                return Err("SD audio read failed");
            }
            let last = track.queued + count as u32 == track.wav.bytes;
            if !unsafe { mymuse_pcm_write(bytes.as_ptr(), count, last) } {
                return Err("Bluetooth audio buffer unavailable");
            }
            track.queued += count as u32;
            space -= count;
        }
        Ok(())
    }
}
