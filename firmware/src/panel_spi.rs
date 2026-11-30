use display_interface::{DataFormat, DisplayError, WriteOnlyDataCommand};
use embedded_hal::{digital::OutputPin, spi::SpiDevice};

pub struct PanelSpi<Spi, Dc> {
    spi: Spi,
    dc: Dc,
    pixels: &'static mut [u8],
}

impl<Spi, Dc> PanelSpi<Spi, Dc> {
    pub fn new(spi: Spi, dc: Dc, pixels: &'static mut [u8]) -> Self {
        Self { spi, dc, pixels }
    }
}

impl<Spi: SpiDevice, Dc: OutputPin> WriteOnlyDataCommand for PanelSpi<Spi, Dc> {
    fn send_commands(&mut self, commands: DataFormat<'_>) -> Result<(), DisplayError> {
        self.dc.set_low().map_err(|_| DisplayError::DCError)?;
        let DataFormat::U8(bytes) = commands else {
            return Err(DisplayError::DataFormatNotImplemented);
        };
        self.spi
            .write(bytes)
            .map_err(|_| DisplayError::BusWriteError)
    }

    fn send_data(&mut self, data: DataFormat<'_>) -> Result<(), DisplayError> {
        self.dc.set_high().map_err(|_| DisplayError::DCError)?;
        let bytes = match data {
            DataFormat::U8(bytes) => bytes,
            DataFormat::U16BEIter(words) => {
                let mut size = 0;
                for word in words {
                    let bytes = self
                        .pixels
                        .get_mut(size..size + 2)
                        .ok_or(DisplayError::OutOfBoundsError)?;
                    bytes.copy_from_slice(&word.to_be_bytes());
                    size += 2;
                }
                // A single SPI transaction keeps CS asserted for the pixel burst.
                &self.pixels[..size]
            }
            _ => return Err(DisplayError::DataFormatNotImplemented),
        };
        self.spi
            .write(bytes)
            .map_err(|_| DisplayError::BusWriteError)
    }
}
