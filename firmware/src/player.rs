#[path = "library_build.rs"]
mod library_build;
#[path = "storage.rs"]
mod storage;
#[path = "stubs.rs"]
mod stubs;

#[cfg(not(feature = "bluetooth"))]
use core::cell::RefCell;
use core::fmt::Write;
use core::mem::MaybeUninit;

#[cfg(not(feature = "bluetooth"))]
use critical_section::Mutex;
use embedded_alloc::LlffHeap as Heap;

use rp235x_hal as hal;
#[cfg(not(feature = "bluetooth"))]
use rp235x_hal::Clock;
#[cfg(not(feature = "bluetooth"))]
use rp235x_hal::clocks::init_clocks_and_plls;
#[cfg(not(feature = "bluetooth"))]
use rp235x_hal::entry;
use rp235x_hal::pac;

#[cfg(not(feature = "bluetooth"))]
use usb_device::{class_prelude::*, prelude::*};
#[cfg(not(feature = "bluetooth"))]
use usbd_serial::{SerialPort, USB_CLASS_CDC};

use alloc::boxed::Box;
use alloc::vec::Vec;

// --- Display Imports ---
#[path = "panel_spi.rs"]
mod panel_spi;
use embedded_graphics::{
    mono_font::{
        MonoFont, MonoTextStyle,
        iso_8859_1::{FONT_5X8, FONT_6X10, FONT_6X12},
    },
    pixelcolor::{Rgb565, Rgb888},
    prelude::*,
    primitives::{PrimitiveStyle, Rectangle, Triangle},
    text::{Baseline, Text},
};
use embedded_hal::spi::MODE_0;
use embedded_hal_bus::spi::ExclusiveDevice;
use fugit::RateExtU32;
use mipidsi::{Builder, models::ST7789, options::ColorInversion};
use panel_spi::PanelSpi;
use rp235x_hal::gpio::FunctionSpi;
use rp235x_hal::spi::Spi;

use mymuse_core::app::App;
use mymuse_core::app::ArtContext;
use mymuse_core::draw::DrawCmd;
#[cfg(not(feature = "bluetooth"))]
use mymuse_core::library::HANDLED_EXTENSIONS;
use mymuse_core::nav::NavState;
use mymuse_core::system::MockSystemInfo;

use self::storage::{DummyTimeSource, SdStorage};
use embedded_sdmmc::SdCard;

#[cfg(not(feature = "bluetooth"))]
use mymuse_hal::AudioOutput;
#[cfg(not(feature = "bluetooth"))]
use mymuse_hal::InputSource;
use mymuse_hal::{Display, Storage};

#[global_allocator]
static HEAP: Heap = Heap::empty();

const HEAP_SIZE: usize = 256 * 1024;
static mut HEAP_MEM: [MaybeUninit<u8>; HEAP_SIZE] = [MaybeUninit::uninit(); HEAP_SIZE];

// --- Framebuffer in RAM ---
const WIDTH: usize = 320;
const HEIGHT: usize = 240;
const STRIP_HEIGHT: usize = 8;
const STRIP_COUNT: usize = HEIGHT.div_ceil(STRIP_HEIGHT);
const STRIPS_PER_PASS: usize = 2;
// Refresh unchanged rows gradually because the panel can't report bad pixels.
const PANEL_REFRESH_INTERVAL_MS: u64 = 100;
static mut PANEL_PIXELS: [u8; 2 * WIDTH * STRIP_HEIGHT] = [0; 2 * WIDTH * STRIP_HEIGHT];
static mut FRAMEBUF: [Rgb565; WIDTH * HEIGHT] = [Rgb565::BLACK; WIDTH * HEIGHT];

#[cfg(not(feature = "bluetooth"))]
#[unsafe(link_section = ".start_block")]
#[used]
pub static IMAGE_DEF: hal::block::ImageDef = hal::block::ImageDef::secure_exe();

// --- USB Serial ---
#[cfg(not(feature = "bluetooth"))]
static SERIAL: Mutex<RefCell<Option<SerialPort<'static, hal::usb::UsbBus>>>> =
    Mutex::new(RefCell::new(None));

#[cfg(not(feature = "bluetooth"))]
struct SerialWriter<'a>(&'a mut SerialPort<'static, hal::usb::UsbBus>);

#[cfg(not(feature = "bluetooth"))]
impl core::fmt::Write for SerialWriter<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let _ = self.0.write(s.as_bytes());
        Ok(())
    }
}

#[cfg(not(feature = "bluetooth"))]
macro_rules! info {
    ($($arg:tt)*) => {
        critical_section::with(|cs| {
            let mut serial_opt = SERIAL.borrow(cs).borrow_mut();
            if let Some(serial) = serial_opt.as_mut() {
                let mut writer = SerialWriter(serial);
                let _ = writeln!(writer, $($arg)*);
            }
        });
    };
}

#[cfg(feature = "bluetooth")]
macro_rules! info {
    ($($arg:tt)*) => {
        let _ = writeln!(SdkSerial, $($arg)*);
    };
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    info!("PANIC: {}", info);
    loop {
        core::hint::spin_loop();
    }
}

// ============================================================================
// Framebuffer Implementation
// ============================================================================

pub struct FrameBuffer<'a> {
    pub buffer: &'a mut [Rgb565],
    pub width: usize,
    pub height: usize,
}

impl<'a> DrawTarget for FrameBuffer<'a> {
    type Color = Rgb565;
    type Error = core::convert::Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        for Pixel(coord, color) in pixels.into_iter() {
            if coord.x >= 0 && coord.y >= 0 {
                let x = coord.x as usize;
                let y = coord.y as usize;

                if x < self.width && y < self.height {
                    self.buffer[y * self.width + x] = color;
                }
            }
        }

        Ok(())
    }
}

impl<'a> OriginDimensions for FrameBuffer<'a> {
    fn size(&self) -> Size {
        Size::new(self.width as u32, self.height as u32)
    }
}

// ============================================================================
// Hardware Display Implementation
// ============================================================================

pub struct HardwareDisplay<D> {
    display: D,
    framebuffer: FrameBuffer<'static>,
    sent_strips: [Option<u64>; STRIP_COUNT],
    staged_strips: [u64; STRIP_COUNT],
    next_strip: usize,
}

impl<D> HardwareDisplay<D> {
    pub fn new(display: D, framebuffer: FrameBuffer<'static>) -> Self {
        Self {
            display,
            framebuffer,
            sent_strips: [None; STRIP_COUNT],
            staged_strips: [0; STRIP_COUNT],
            next_strip: STRIP_COUNT,
        }
    }
}

impl<D> Display for HardwareDisplay<D>
where
    D: DrawTarget<Color = Rgb565>,
{
    fn measure_text(&self, text: &str, size: u16) -> f32 {
        let font = ui_font(size);
        let count = text.chars().count() as u32;
        (count * font.character_size.width + count.saturating_sub(1) * font.character_spacing)
            as f32
    }

    fn present(&mut self, cmds: &[DrawCmd], _art: &ArtContext<'_>) {
        self.stage(cmds);
        self.flush(STRIP_COUNT);
    }
}

impl<D: DrawTarget<Color = Rgb565>> HardwareDisplay<D> {
    fn stage(&mut self, cmds: &[DrawCmd]) {
        // Clear the RAM buffer
        self.framebuffer.buffer.fill(Rgb565::BLACK);

        // Draw commands into RAM
        for cmd in cmds {
            match cmd {
                DrawCmd::Rect {
                    x, y, w, h, color, ..
                } => {
                    let color = rgb_from_u32(*color);

                    let _ = Rectangle::new(Point::new(*x, *y), Size::new(*w, *h))
                        .into_styled(PrimitiveStyle::with_fill(color))
                        .draw(&mut self.framebuffer);
                }

                DrawCmd::GradientRect {
                    x,
                    y,
                    w,
                    h,
                    color_start,
                    color_end,
                } => {
                    for row in 0..*h {
                        let span = h.saturating_sub(1).max(1);
                        let channel = |shift: u32| {
                            let start = (*color_start >> shift) & 0xff;
                            let end = (*color_end >> shift) & 0xff;
                            ((start * (span - row) + end * row) / span) as u8
                        };
                        let color = Rgb565::from(Rgb888::new(channel(16), channel(8), channel(0)));
                        let area =
                            Rectangle::new(Point::new(*x, *y + row as i32), Size::new(*w, 1));
                        let _ = self.framebuffer.fill_solid(&area, color);
                    }
                }

                DrawCmd::Text {
                    x,
                    y,
                    text,
                    color,
                    size,
                    clip_left,
                    clip_right,
                } => {
                    let font = ui_font(*size);
                    let style = MonoTextStyle::new(font, rgb_from_u32(*color));
                    let clip = Rectangle::new(
                        Point::new(*clip_left, 0),
                        Size::new(
                            clip_right.saturating_sub(*clip_left).max(0) as u32,
                            HEIGHT as u32,
                        ),
                    );
                    let _ = Text::with_baseline(text, Point::new(*x, *y), style, Baseline::Top)
                        .draw(&mut self.framebuffer.clipped(&clip));
                }

                DrawCmd::Triangle {
                    x, y, w, h, color, ..
                } => {
                    let color = rgb_from_u32(*color);

                    let points = [
                        Point::new(*x, *y),
                        Point::new(*x, *y + *h as i32),
                        Point::new(*x + *w as i32, *y + (*h as i32 / 2)),
                    ];

                    let _ = Triangle::new(points[0], points[1], points[2])
                        .into_styled(PrimitiveStyle::with_fill(color))
                        .draw(&mut self.framebuffer);
                }

                _ => {}
            }
        }

        for (hash, pixels) in self
            .staged_strips
            .iter_mut()
            .zip(self.framebuffer.buffer.chunks(WIDTH * STRIP_HEIGHT))
        {
            *hash = pixels.iter().fold(5381u64, |hash, pixel| {
                hash.wrapping_mul(33) ^ u64::from(pixel.into_storage())
            });
        }
        self.next_strip = 0;
    }

    fn flush(&mut self, mut budget: usize) -> bool {
        while self.next_strip < STRIP_COUNT && budget != 0 {
            let index = self.next_strip;
            self.next_strip += 1;
            let fingerprint = self.staged_strips[index];
            if self.sent_strips[index] == Some(fingerprint) {
                continue;
            }
            budget -= 1;
            let top = index * STRIP_HEIGHT;
            let bottom = (top + STRIP_HEIGHT).min(HEIGHT);
            let pixels = &self.framebuffer.buffer[top * WIDTH..bottom * WIDTH];
            let area = Rectangle::new(
                Point::new(0, top as i32),
                Size::new(WIDTH as u32, (bottom - top) as u32),
            );
            if self
                .display
                .fill_contiguous(&area, pixels.iter().copied())
                .is_ok()
            {
                self.sent_strips[index] = Some(fingerprint);
            } else {
                self.sent_strips[index] = None;
                info!("LCD transfer failed at row {}", top);
            }
        }
        self.next_strip < STRIP_COUNT
    }
}

fn ui_font(size: u16) -> &'static MonoFont<'static> {
    match size {
        0..=8 => &FONT_5X8,
        9..=10 => &FONT_6X10,
        _ => &FONT_6X12,
    }
}

fn rgb_from_u32(color: u32) -> Rgb565 {
    let r = ((color >> 16) & 0xFF) as u8;
    let g = ((color >> 8) & 0xFF) as u8;
    let b = (color & 0xFF) as u8;

    Rgb565::from(Rgb888::new(r, g, b))
}

// ============================================================================
// Main Entry Point
// ============================================================================

#[cfg_attr(not(feature = "bluetooth"), entry)]
fn main() -> ! {
    unsafe {
        HEAP.init(core::ptr::addr_of_mut!(HEAP_MEM) as usize, HEAP_SIZE);
    }

    let mut pac = pac::Peripherals::take().unwrap();
    let core_periph = cortex_m::Peripherals::take().unwrap();

    let sio = hal::Sio::new(pac.SIO);
    #[cfg(not(feature = "bluetooth"))]
    let (mut delay, sd_timer, peripheral_hz, usb_clock) = {
        let mut watchdog = hal::Watchdog::new(pac.WATCHDOG);
        let clocks = init_clocks_and_plls(
            12_000_000,
            pac.XOSC,
            pac.CLOCKS,
            pac.PLL_SYS,
            pac.PLL_USB,
            &mut pac.RESETS,
            &mut watchdog,
        )
        .ok()
        .unwrap();
        let delay =
            cortex_m::delay::Delay::new(core_periph.SYST, clocks.system_clock.freq().to_Hz());
        let timer = hal::Timer::new_timer0(pac.TIMER0, &mut pac.RESETS, &clocks);
        (
            delay,
            timer,
            clocks.peripheral_clock.freq(),
            clocks.usb_clock,
        )
    };
    #[cfg(feature = "bluetooth")]
    let (mut delay, sd_timer, peripheral_hz) = {
        let delay = cortex_m::delay::Delay::new(core_periph.SYST, unsafe { sdk_system_hz() });
        (delay, SdkDelay, unsafe { sdk_peripheral_hz() }.Hz())
    };

    let pins = hal::gpio::Pins::new(
        pac.IO_BANK0,
        pac.PADS_BANK0,
        sio.gpio_bank0,
        &mut pac.RESETS,
    );

    #[cfg(feature = "bluetooth")]
    let mut bluetooth = Bluetooth::initialize();

    // --- 0. Setup USB Serial ---
    #[cfg(not(feature = "bluetooth"))]
    let mut usb_dev = {
        let usb_alloc = UsbBusAllocator::new(hal::usb::UsbBus::new(
            pac.USB,
            pac.USB_DPRAM,
            usb_clock,
            true,
            &mut pac.RESETS,
        ));

        let usb_bus: &'static UsbBusAllocator<hal::usb::UsbBus> = Box::leak(Box::new(usb_alloc));

        let serial = SerialPort::new(usb_bus);

        critical_section::with(|cs| {
            SERIAL.borrow(cs).replace(Some(serial));
        });

        let mut usb_dev = UsbDeviceBuilder::new(usb_bus, UsbVidPid(0x2e8a, 0x000a))
            .strings(&[StringDescriptors::default()
                .manufacturer("MyMuse")
                .product("RP2350 MyMuse")
                .serial_number("123456")])
            .unwrap()
            .device_class(USB_CLASS_CDC)
            .build();

        for _ in 0..200_000 {
            critical_section::with(|cs| {
                let mut serial_opt = SERIAL.borrow(cs).borrow_mut();

                if let Some(serial) = serial_opt.as_mut() {
                    usb_dev.poll(&mut [serial]);
                }
            });
        }

        usb_dev
    };

    // --- 1. Setup SPI Display ---
    let sck = pins.gpio18.into_function::<FunctionSpi>();
    let mosi = pins.gpio19.into_function::<FunctionSpi>();

    let dc = pins.gpio16.into_push_pull_output();
    let cs = pins.gpio20.into_push_pull_output();
    let rst = pins.gpio17.into_push_pull_output();

    // Setup D-Pad
    let pin_up = pins.gpio0.into_pull_up_input();
    let pin_down = pins.gpio1.into_pull_up_input();
    let pin_left = pins.gpio2.into_pull_up_input();
    let pin_right = pins.gpio3.into_pull_up_input();
    let pin_mid = pins.gpio4.into_pull_up_input();

    let spi: Spi<_, _, _, 8> = Spi::new(pac.SPI0, (mosi, sck)).init(
        &mut pac.RESETS,
        peripheral_hz,
        12_000_000u32.Hz(),
        MODE_0,
    );

    let spi_device = ExclusiveDevice::new_no_delay(spi, cs).unwrap();

    // The display owns this scratch buffer for the lifetime of the player.
    let panel_pixels = unsafe { &mut *core::ptr::addr_of_mut!(PANEL_PIXELS) };
    let di = PanelSpi::new(spi_device, dc, panel_pixels);

    delay.delay_ms(100);

    let display = Builder::new(ST7789, di)
        .reset_pin(rst)
        .display_size(HEIGHT as u16, WIDTH as u16)
        .invert_colors(ColorInversion::Normal)
        .orientation(mipidsi::options::Orientation::new().rotate(mipidsi::options::Rotation::Deg90))
        .init(&mut delay)
        .unwrap();

    // Create framebuffer from static RAM array
    let framebuf = FrameBuffer {
        buffer: unsafe { &mut *core::ptr::addr_of_mut!(FRAMEBUF) },
        width: WIDTH,
        height: HEIGHT,
    };

    let mut display = HardwareDisplay::new(display, framebuf);

    // --- 2. Setup SD Card (SPI1) ---
    info!("Initializing SD Card...");

    // MISO=12, CS=13, SCK=14, MOSI=15
    let sd_miso = pins.gpio12.into_function::<FunctionSpi>();
    let sd_cs = pins.gpio13.into_push_pull_output();
    let sd_sck = pins.gpio14.into_function::<FunctionSpi>();
    let sd_mosi = pins.gpio15.into_function::<FunctionSpi>();

    let sd_spi: Spi<_, _, _, 8> = Spi::new(pac.SPI1, (sd_mosi, sd_miso, sd_sck)).init(
        &mut pac.RESETS,
        peripheral_hz,
        400_000u32.Hz(),
        MODE_0,
    );

    let sd_spi_device = ExclusiveDevice::new_no_delay(sd_spi, sd_cs).unwrap();

    let sd_card = SdCard::new(sd_spi_device, sd_timer);

    if sd_card.get_card_type().is_some() {
        // Initialize at the identification clock, then raise the bus speed
        // for bulk reads. Stereo WAV alone needs 176,400 bytes per second.
        let actual = sd_card.spi(|device| {
            device
                .bus_mut()
                .set_baudrate(peripheral_hz, 8_000_000u32.Hz())
        });
        info!("SD SPI clock: {} Hz", actual.to_Hz());
    }
    let mut storage = SdStorage::new(sd_card, DummyTimeSource);

    info!("SD Card initialized.");
    info!("MyMuse booting!");

    // --- 3. App Setup ---
    #[cfg(not(feature = "bluetooth"))]
    let mut audio = stubs::StubAudio;

    #[cfg(not(feature = "bluetooth"))]
    let mut input = stubs::Dpad::new(pin_up, pin_down, pin_left, pin_right, pin_mid);

    let _decoder = stubs::StubDecoder;

    // Scan SD card for audio files
    info!("Scanning SD card for files...");

    let files_result = storage.list_files(playback_extensions());

    let files = match files_result {
        Ok(f) => {
            info!("SD Card scan successful. Found {} audio files.", f.len());

            for (path, _size) in f.iter().take(20) {
                info!(" - {}", path);
            }

            f
        }

        Err(_) => {
            info!("ERROR: SD Card scan failed! Check wiring or format.");

            let mut cmds = Vec::new();

            cmds.push(DrawCmd::rect(0, 0, 320, 240, 0xFF000000));

            cmds.push(DrawCmd::text(
                10,
                100,
                "SD CARD ERROR",
                0xFFFF0000,
                20,
                0,
                320,
            ));

            cmds.push(DrawCmd::text(
                10,
                130,
                "Check wiring or format",
                0xFFFFFFFF,
                10,
                0,
                320,
            ));

            let art = ArtContext {
                pane_current: None,
                pane_previous: None,
                now: None,
                pane_progress: 1.0,
            };

            display.present(&cmds, &art);

            delay.delay_ms(5000);

            Vec::new()
        }
    };

    // ------------------------------------------------------------------------
    // Build the artist / album / track hierarchy using SD-card metadata.
    // This replaces build_library(&paths), which only used filenames.
    // ------------------------------------------------------------------------

    let library = library_build::build_library_from_storage(&mut storage, files);

    info!("Library built: {} artists found.", library.len());

    #[allow(unused_mut)]
    let mut nav = NavState::new(library);
    #[cfg(feature = "bluetooth")]
    if let Some(bluetooth) = &mut bluetooth {
        nav.enable_bluetooth();
        if let Some(menu) = &mut nav.bluetooth {
            menu.restore_remembered(bluetooth.load_remembered());
        }
    }

    let boot_ms = now_ms(&sd_timer);
    #[cfg(feature = "bluetooth")]
    let mut audio = audio_playback::AudioPlayback::new(&storage);
    let mut app = App::new(nav, Box::new(MockSystemInfo::new()), 1.16, boot_ms);

    info!("entering main loop");

    // --- 4. Main Loop ---
    #[cfg(feature = "bluetooth")]
    let mut tick = 0u32;
    let mut last_render_ms = 0;
    let mut needs_redraw = true;
    let mut first_frame_complete = false;
    let mut refresh_strip = 0;
    let mut refresh_due = boot_ms + PANEL_REFRESH_INTERVAL_MS;
    #[cfg(feature = "bluetooth")]
    let mut startup_reconnect_after = None;
    #[cfg(feature = "bluetooth")]
    let mut playback_error: Option<(&'static str, mymuse_core::app::AudioState)> = None;
    #[cfg(feature = "bluetooth")]
    let _input_pins = (pin_up, pin_down, pin_left, pin_right, pin_mid);
    #[cfg(feature = "bluetooth")]
    buffered_dpad::start().expect("D-pad sampler could not start");

    loop {
        #[cfg(not(feature = "bluetooth"))]
        critical_section::with(|cs| {
            let mut serial_opt = SERIAL.borrow(cs).borrow_mut();

            if let Some(serial) = serial_opt.as_mut() {
                usb_dev.poll(&mut [serial]);
            }
        });

        let now = now_ms(&sd_timer);
        let mut audio_state = audio.state();
        #[cfg(feature = "bluetooth")]
        {
            if let Err(error) = audio.refill() {
                audio.stop();
                playback_error = Some((error, stopped_audio(audio_state)));
                info!("Playback: {}", error);
                needs_redraw = true;
            }
            audio_state = playback_error.map_or_else(|| audio.state(), |(_, state)| state);
        }

        #[cfg(not(feature = "bluetooth"))]
        let mut next_input = || input.poll(now).map(|action| (action, now));
        #[cfg(feature = "bluetooth")]
        let next_input = buffered_dpad::pop;

        while let Some((action, sampled_ms)) = next_input() {
            #[cfg(feature = "bluetooth")]
            {
                app.seek_on_release = audio.seek_on_release();
            }
            if let Some(intent) = app.handle_input(action, sampled_ms, audio_state) {
                #[cfg(not(feature = "bluetooth"))]
                audio.execute(intent);
                #[cfg(feature = "bluetooth")]
                {
                    if let mymuse_core::app::PlaybackIntent::Play { ref path, .. } = intent {
                        info!("Opening track: {}", path);
                        playback_error = None;
                    }
                    if playback_error.is_none() {
                        if let Err(error) = audio.execute(intent) {
                            audio.stop();
                            playback_error = Some((error, stopped_audio(audio_state)));
                            info!("Playback: {}", error);
                        }
                    }
                }
                #[cfg(feature = "bluetooth")]
                {
                    audio_state = playback_error.map_or_else(|| audio.state(), |(_, state)| state);
                }
                #[cfg(not(feature = "bluetooth"))]
                {
                    audio_state = audio.state();
                }
            }

            needs_redraw = true;
        }

        #[cfg(feature = "bluetooth")]
        if let Some(bluetooth) = &mut bluetooth {
            let allow_startup_reconnect =
                startup_reconnect_after.is_some_and(|deadline| now >= deadline);
            needs_redraw |= bluetooth.service(&mut app.nav, allow_startup_reconnect);
        }

        #[cfg(feature = "bluetooth")]
        {
            app.seek_on_release = audio.seek_on_release();
        }
        if let Some(intent) = app.tick(now, audio_state) {
            #[cfg(not(feature = "bluetooth"))]
            audio.execute(intent);
            #[cfg(feature = "bluetooth")]
            {
                if let mymuse_core::app::PlaybackIntent::Play { ref path, .. } = intent {
                    info!("Opening track: {}", path);
                }
                if let Err(error) = audio.execute(intent) {
                    audio.stop();
                    playback_error = Some((error, stopped_audio(audio_state)));
                    info!("Playback: {}", error);
                }
                audio_state = playback_error.map_or_else(|| audio.state(), |(_, state)| state);
            }
            #[cfg(not(feature = "bluetooth"))]
            {
                audio_state = audio.state();
            }
            needs_redraw = true;
        }

        if first_frame_complete && display.next_strip == STRIP_COUNT && now >= refresh_due {
            display.sent_strips[refresh_strip] = None;
            refresh_strip = (refresh_strip + 1) % STRIP_COUNT;
            refresh_due = now + PANEL_REFRESH_INTERVAL_MS;
            needs_redraw = true;
        }

        // Throttled rendering at ~20 FPS
        if display.next_strip == STRIP_COUNT && now.saturating_sub(last_render_ms) >= 50 {
            needs_redraw = true;
        }

        // Finish the current LCD frame before reusing the framebuffer. Keep
        // handling input and coalesce its redraws into the next frame.
        if needs_redraw && display.next_strip == STRIP_COUNT {
            needs_redraw = false;
            #[allow(unused_mut)]
            let mut frame = {
                let measure = |text: &str, size: u16| display.measure_text(text, size);

                app.render(now, &audio_state, "00:00", &measure)
            };

            #[cfg(feature = "bluetooth")]
            if let Some((error, _)) = playback_error {
                frame
                    .cmds
                    .push(DrawCmd::rect(0, 178, WIDTH as u32, 17, 0xFF381717));
                frame.cmds.push(DrawCmd::text(
                    5,
                    181,
                    error,
                    0xFFFFFFFF,
                    10,
                    5,
                    WIDTH as i32 - 5,
                ));
            }
            display.stage(&frame.cmds);

            last_render_ms = now;
        }

        #[cfg(feature = "bluetooth")]
        {
            tick = tick.wrapping_add(1);
        }

        #[cfg(feature = "bluetooth")]
        if tick % 100 == 0 {
            let (gap_ms, dropped) = buffered_dpad::take_diagnostics();
            if gap_ms >= 12 || dropped != 0 {
                info!(
                    "D-pad sampling: longest gap {} ms, {} dropped events",
                    gap_ms, dropped
                );
            }
            let missing_frames = audio.take_underruns();
            if missing_frames != 0 {
                info!("Playback buffer underrun: {} frames", missing_frames);
            }
        }

        let display_pending = display.flush(STRIPS_PER_PASS);
        if !display_pending && !first_frame_complete {
            first_frame_complete = true;
            #[cfg(feature = "bluetooth")]
            {
                startup_reconnect_after = Some(now_ms(&sd_timer) + 400);
            }
        }
        delay.delay_ms(if display_pending { 1 } else { 5 });
    }
}

#[cfg(not(feature = "bluetooth"))]
fn now_ms(timer: &hal::Timer<hal::timer::CopyableTimer0>) -> u64 {
    timer.get_counter().ticks() / 1_000
}

#[cfg(feature = "bluetooth")]
#[path = "sdk_bluetooth.rs"]
mod sdk_bluetooth;
#[cfg(feature = "bluetooth")]
use sdk_bluetooth::*;

#[cfg(feature = "bluetooth")]
#[unsafe(no_mangle)]
extern "C" fn mymuse_main() -> ! {
    main()
}

fn playback_extensions() -> &'static [&'static str] {
    #[cfg(feature = "compressed-audio")]
    {
        &["wav", "mp3", "flac"]
    }
    #[cfg(all(feature = "bluetooth", not(feature = "compressed-audio")))]
    {
        &["wav"]
    }
    #[cfg(not(feature = "bluetooth"))]
    {
        &HANDLED_EXTENSIONS
    }
}

#[cfg(feature = "bluetooth")]
#[path = "audio_playback.rs"]
mod audio_playback;

#[cfg(feature = "bluetooth")]
#[path = "buffered_dpad.rs"]
mod buffered_dpad;

#[cfg(feature = "bluetooth")]
fn stopped_audio(mut audio: mymuse_core::app::AudioState) -> mymuse_core::app::AudioState {
    audio.is_paused = true;
    audio.is_empty = false;
    audio
}
