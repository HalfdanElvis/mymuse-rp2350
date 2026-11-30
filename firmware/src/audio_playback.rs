use embedded_sdmmc::{BlockDevice, TimeSource};
use mymuse_core::app::{AudioState, PlaybackIntent};

#[cfg(feature = "compressed-audio")]
#[path = "decoder.rs"]
mod decoder;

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

enum Stream<'a, D: BlockDevice, T: TimeSource> {
    Wav(PlaybackFile<'a, D, T>, Wav),
    #[cfg(feature = "compressed-audio")]
    Compressed(decoder::Decoder<'a, D, T>),
}

impl<D: BlockDevice, T: TimeSource> Stream<'_, D, T> {
    fn rate(&self) -> u32 {
        match self {
            Self::Wav(_, wav) => wav.rate,
            #[cfg(feature = "compressed-audio")]
            Self::Compressed(decoder) => decoder.rate,
        }
    }

    fn bytes(&self) -> Option<u32> {
        match self {
            Self::Wav(_, wav) => Some(wav.bytes),
            #[cfg(feature = "compressed-audio")]
            Self::Compressed(decoder) => decoder.frames.map(|frames| frames * 4),
        }
    }

    fn seek(&mut self, offset: u32) -> Result<(), &'static str> {
        match self {
            Self::Wav(file, wav) => file.seek(wav.start + offset).map_err(|_| "SD seek failed"),
            #[cfg(feature = "compressed-audio")]
            Self::Compressed(decoder) => decoder.seek(offset / 4),
        }
    }

    fn read(&mut self, samples: &mut [i16]) -> Result<usize, &'static str> {
        match self {
            Self::Wav(file, _) => {
                let bytes = pcm_bytes_mut(samples);
                if file.read(bytes) != Ok(bytes.len()) {
                    return Err("SD audio read failed");
                }
                Ok(bytes.len())
            }
            #[cfg(feature = "compressed-audio")]
            Self::Compressed(decoder) => Ok(decoder.read_stereo(samples)? * 4),
        }
    }
}

// RP2350 is little-endian, matching the WAV and Bluetooth PCM byte order.
fn pcm_bytes_mut(samples: &mut [i16]) -> &mut [u8] {
    unsafe {
        core::slice::from_raw_parts_mut(
            samples.as_mut_ptr().cast(),
            core::mem::size_of_val(samples),
        )
    }
}

struct Track<'a, D: BlockDevice, T: TimeSource> {
    stream: Stream<'a, D, T>,
    eof: bool,
    start_offset: u32,
    queued: u32,
    paused: bool,
    ended: bool,
}

pub struct AudioPlayback<'a, D: BlockDevice, T: TimeSource> {
    storage: &'a SdStorage<D, T>,
    track: Option<Track<'a, D, T>>,
}

impl<'a, D: BlockDevice, T: TimeSource> AudioPlayback<'a, D, T> {
    pub fn new(storage: &'a SdStorage<D, T>) -> Self {
        Self {
            storage,
            track: None,
        }
    }

    pub fn seek_on_release(&self) -> bool {
        #[cfg(feature = "compressed-audio")]
        return self
            .track
            .as_ref()
            .is_some_and(|track| matches!(track.stream, Stream::Compressed(_)));
        #[cfg(not(feature = "compressed-audio"))]
        false
    }

    pub fn state(&self) -> AudioState {
        let Some(track) = &self.track else {
            return AudioState::idle();
        };
        let consumed = unsafe { mymuse_pcm_position() };
        let position = if track.ended {
            track.queued
        } else {
            track
                .start_offset
                .saturating_add(consumed)
                .min(track.queued)
        };
        let bytes_per_second = (track.stream.rate() * 4) as f32;
        AudioState {
            position_secs: position as f32 / bytes_per_second,
            is_paused: track.paused,
            is_empty: track.ended || (track.eof && position == track.queued),
            duration_secs: track
                .stream
                .bytes()
                .or(track.eof.then_some(track.queued))
                .map(|bytes| bytes as f32 / bytes_per_second),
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
                let stream = match path.rsplit_once('.').map(|(_, ext)| ext) {
                    #[cfg(feature = "compressed-audio")]
                    Some(ext)
                        if ext.eq_ignore_ascii_case("mp3") || ext.eq_ignore_ascii_case("flac") =>
                    {
                        Stream::Compressed(decoder::Decoder::open(
                            file,
                            ext.eq_ignore_ascii_case("flac"),
                        )?)
                    }
                    _ => {
                        let wav = Wav::parse(&file)?;
                        Stream::Wav(file, wav)
                    }
                };
                if stream.rate() != rate {
                    return Err(match stream.rate() {
                        48_000 => "48 kHz file. Bluetooth needs 44.1 kHz.",
                        96_000 => "96 kHz file. Bluetooth needs 44.1 kHz.",
                        _ => "Bluetooth playback requires 44.1 kHz audio",
                    });
                }
                if !unsafe { mymuse_pcm_prepare() } {
                    return Err("Bluetooth disconnected");
                }
                self.track = Some(Track {
                    stream,
                    eof: false,
                    start_offset: 0,
                    queued: 0,
                    paused: false,
                    ended: false,
                });
                self.seek(from_secs, false)?;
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
            PlaybackIntent::SeekTo(seconds) => self.seek(seconds, true)?,
        }
        Ok(())
    }

    pub fn stop(&mut self) {
        if self.track.take().is_some() {
            unsafe { mymuse_pcm_finish() };
        }
    }

    fn seek(&mut self, seconds: f32, restart: bool) -> Result<(), &'static str> {
        let Some(track) = &mut self.track else {
            return Ok(());
        };
        if track.ended && !unsafe { mymuse_pcm_prepare() } {
            return Err("Bluetooth disconnected");
        }
        track.ended = false;
        unsafe { mymuse_pcm_flush() };
        let frames = (seconds * track.stream.rate() as f32) as u32;
        let limit = track.stream.bytes().unwrap_or(u32::MAX) / 4;
        track.start_offset = frames.min(limit) * 4;
        track.queued = track.start_offset;
        track.eof = false;
        if track.start_offset != 0 || seconds != 0.0 || restart {
            let started = super::now_ms(&super::SdkDelay);
            track.stream.seek(track.start_offset)?;
            if restart {
                use core::fmt::Write;
                let elapsed = super::now_ms(&super::SdkDelay).saturating_sub(started);
                let _ = writeln!(
                    super::SdkSerial,
                    "Decoder seek to {:.1}s took {} ms",
                    seconds,
                    elapsed
                );
            }
        }
        // Restart with about 46 ms of PCM on a compressed seek. Fill the
        // rest of the ring during normal playback instead of delaying resume.
        if restart && self.seek_on_release() {
            self.refill_up_to(8 * 1024)?;
        } else {
            self.refill()?;
        }
        let paused = self.track.as_ref().unwrap().paused;
        unsafe { mymuse_pcm_pause(paused) };
        Ok(())
    }

    pub fn take_underruns(&self) -> u32 {
        unsafe { mymuse_pcm_take_underruns() }
    }

    pub fn refill(&mut self) -> Result<(), &'static str> {
        self.refill_up_to(usize::MAX)
    }

    fn refill_up_to(&mut self, budget: usize) -> Result<(), &'static str> {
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

        if track.eof
            && track
                .start_offset
                .saturating_add(unsafe { mymuse_pcm_position() })
                >= track.queued
        {
            track.ended = true;
            unsafe { mymuse_pcm_finish() };
            return Ok(());
        }

        let mut samples = [0i16; 512];
        let mut space = unsafe { mymuse_pcm_space() }.min(budget);
        while space >= 4 && !track.eof {
            // WAV reads exactly the data chunk. Compressed decoders report EOF
            // with a short read and may not advertise a duration up front.
            let available = match &track.stream {
                Stream::Wav(_, wav) => (wav.bytes - track.queued) as usize,
                #[cfg(feature = "compressed-audio")]
                Stream::Compressed(_) => usize::MAX,
            };
            let requested = 1024.min(space).min(available) / 4 * 4;
            let count = if requested == 0 {
                0
            } else {
                track.stream.read(&mut samples[..requested / 2])?
            };
            track.eof = count < requested || count == available;
            let bytes = pcm_bytes_mut(&mut samples)[..count].as_ptr();
            if !unsafe { mymuse_pcm_write(bytes, count, track.eof) } {
                return Err("Bluetooth audio buffer unavailable");
            }
            track.queued = track
                .queued
                .checked_add(count as u32)
                .ok_or("Track is too long")?;
            space -= count;
        }
        Ok(())
    }
}
