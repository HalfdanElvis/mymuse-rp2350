use alloc::boxed::Box;
use core::{ffi::c_void, ptr::NonNull};

use embedded_sdmmc::{BlockDevice, TimeSource};

use super::PlaybackFile;

#[repr(C)]
struct AudioIo {
    context: *mut c_void,
    read: extern "C" fn(*mut c_void, *mut u8, usize) -> usize,
    seek: extern "C" fn(*mut c_void, i32, i32) -> bool,
    tell: extern "C" fn(*mut c_void, *mut i64) -> bool,
}

unsafe extern "C" {
    fn mymuse_decoder_open(
        io: &AudioIo,
        flac: bool,
        rate: &mut u32,
        channels: &mut u32,
        frames: &mut u64,
    ) -> *mut c_void;
    fn mymuse_decoder_read(decoder: NonNull<c_void>, samples: *mut i16, frames: usize) -> usize;
    fn mymuse_decoder_seek(decoder: NonNull<c_void>, frame: u64) -> bool;
    fn mymuse_decoder_close(decoder: NonNull<c_void>);
}

struct Source<'a, D: BlockDevice, T: TimeSource> {
    file: PlaybackFile<'a, D, T>,
    offset: u32,
    read_failed: bool,
}

impl<D: BlockDevice, T: TimeSource> Source<'_, D, T> {
    extern "C" fn read(context: *mut c_void, data: *mut u8, size: usize) -> usize {
        let source = unsafe { &mut *context.cast::<Self>() };
        if size == 0 {
            return 0;
        }
        let bytes = unsafe { core::slice::from_raw_parts_mut(data, size) };
        match source.file.read(bytes) {
            Ok(count) => {
                source.offset += count as u32;
                count
            }
            Err(()) => {
                source.read_failed = true;
                0
            }
        }
    }

    extern "C" fn seek(context: *mut c_void, offset: i32, origin: i32) -> bool {
        let source = unsafe { &mut *context.cast::<Self>() };
        let base = match origin {
            0 => 0,
            1 => source.offset,
            2 => source.file.len(),
            _ => return false,
        };
        let Ok(position) = u32::try_from(i64::from(base) + i64::from(offset)) else {
            return false;
        };
        if position > source.file.len() || source.file.seek(position).is_err() {
            return false;
        }
        source.offset = position;
        true
    }

    extern "C" fn tell(context: *mut c_void, offset: *mut i64) -> bool {
        unsafe { *offset = i64::from((*context.cast::<Self>()).offset) };
        true
    }
}

pub struct Decoder<'a, D: BlockDevice, T: TimeSource> {
    handle: NonNull<c_void>,
    source: Box<Source<'a, D, T>>,
    channels: u32,
    pub rate: u32,
    pub frames: Option<u32>,
}

impl<'a, D: BlockDevice, T: TimeSource> Decoder<'a, D, T> {
    pub fn open(file: PlaybackFile<'a, D, T>, flac: bool) -> Result<Self, &'static str> {
        let mut source = Box::new(Source {
            file,
            offset: 0,
            read_failed: false,
        });
        let io = AudioIo {
            context: core::ptr::from_mut(source.as_mut()).cast(),
            read: Source::<D, T>::read,
            seek: Source::<D, T>::seek,
            tell: Source::<D, T>::tell,
        };
        let (mut rate, mut channels, mut frames) = (0, 0, 0);
        let handle = NonNull::new(unsafe {
            mymuse_decoder_open(&io, flac, &mut rate, &mut channels, &mut frames)
        })
        .ok_or("Could not open MP3 or FLAC stream")?;
        let decoder = Self {
            handle,
            source,
            channels,
            rate,
            frames: u32::try_from(frames)
                .ok()
                .filter(|n| *n != 0 && *n <= u32::MAX / 4),
        };
        if !matches!(channels, 1 | 2) {
            return Err("Use mono or stereo audio");
        }
        Ok(decoder)
    }

    pub fn seek(&mut self, frame: u32) -> Result<(), &'static str> {
        if unsafe { mymuse_decoder_seek(self.handle, frame.into()) } && !self.source.read_failed {
            Ok(())
        } else {
            Err("Compressed audio seek failed")
        }
    }

    pub fn read_stereo(&mut self, samples: &mut [i16]) -> Result<usize, &'static str> {
        let frames =
            unsafe { mymuse_decoder_read(self.handle, samples.as_mut_ptr(), samples.len() / 2) };
        if self.source.read_failed {
            return Err("SD audio read failed");
        }
        if self.channels == 1 {
            for frame in (0..frames).rev() {
                samples[2 * frame] = samples[frame];
                samples[2 * frame + 1] = samples[frame];
            }
        }
        Ok(frames)
    }
}

impl<D: BlockDevice, T: TimeSource> Drop for Decoder<'_, D, T> {
    fn drop(&mut self) {
        unsafe { mymuse_decoder_close(self.handle) };
    }
}

// Keep decoder allocations in the player's heap. The C runtime has only
// the small amount of SRAM left between static data and the main stack.
const ALLOCATION_ALIGNMENT: usize = 8;
const HEADER_SIZE: usize = ALLOCATION_ALIGNMENT;

fn decoder_layout(size: usize) -> Option<core::alloc::Layout> {
    core::alloc::Layout::from_size_align(size.checked_add(HEADER_SIZE)?, ALLOCATION_ALIGNMENT).ok()
}

#[unsafe(no_mangle)]
extern "C" fn mymuse_decoder_alloc(size: usize, _: *mut c_void) -> *mut c_void {
    let Some(layout) = decoder_layout(size) else {
        return core::ptr::null_mut();
    };
    let base = unsafe { alloc::alloc::alloc(layout) };
    if base.is_null() {
        return base.cast();
    }
    unsafe {
        base.cast::<usize>().write(size);
        base.add(HEADER_SIZE).cast()
    }
}

#[unsafe(no_mangle)]
extern "C" fn mymuse_decoder_free(data: *mut c_void, _: *mut c_void) {
    if data.is_null() {
        return;
    }
    unsafe {
        let base = data.cast::<u8>().sub(HEADER_SIZE);
        let size = base.cast::<usize>().read();
        alloc::alloc::dealloc(base, decoder_layout(size).unwrap());
    }
}

#[unsafe(no_mangle)]
extern "C" fn mymuse_decoder_realloc(
    data: *mut c_void,
    size: usize,
    context: *mut c_void,
) -> *mut c_void {
    if data.is_null() {
        return mymuse_decoder_alloc(size, context);
    }
    let Some(new_layout) = decoder_layout(size) else {
        return core::ptr::null_mut();
    };
    unsafe {
        let base = data.cast::<u8>().sub(HEADER_SIZE);
        let old_size = base.cast::<usize>().read();
        let new_base =
            alloc::alloc::realloc(base, decoder_layout(old_size).unwrap(), new_layout.size());
        if new_base.is_null() {
            return new_base.cast();
        }
        new_base.cast::<usize>().write(size);
        new_base.add(HEADER_SIZE).cast()
    }
}
