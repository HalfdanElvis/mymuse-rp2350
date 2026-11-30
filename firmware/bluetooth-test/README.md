# Bluetooth test tone on Waveshare RP2350B-Plus-W

This standalone test builds Raspberry Pi's BTstack A2DP source example with
the Waveshare board's radio GPIOs. It tests Bluetooth Classic, SBC streaming,
and the headphones before the transport is integrated into MyMuse.

## Build on Linux

Install CMake, Make, Python 3, an Arm bare-metal GCC toolchain, and libusb
development headers. Check out compatible versions of
[pico-sdk](https://github.com/raspberrypi/pico-sdk),
[pico-examples](https://github.com/raspberrypi/pico-examples), and
[pico-extras](https://github.com/raspberrypi/pico-extras).
In the SDK checkout run `git submodule update --init --recursive`.

From the MyMuse RP2350 checkout run:

```bash
./firmware/bluetooth-test/build.sh ../pico-sdk ../pico-examples ../pico-extras /tmp/mymuse-a2dp-build
```

## Flash and listen

1. Disconnect the headphones from any phone or laptop and put them into pairing mode.
2. Keep other discoverable Bluetooth audio devices out of pairing mode. The
   upstream demo scans for a discoverable audio device and tries the first match.
3. Connect the board by USB-C. Hold **BOOT**, tap **RESET**, then release **BOOT**.
4. Copy the UF2 printed by the build script to the removable drive.
5. Listen for the sine tone. On the serial console, look for discovery, stream
   establishment, and stream start. If auto-pairing fails, check whether the demo
   reports the headphones and what status it returns.

To restore the player, repeat the BOOT and RESET sequence and copy the MyMuse UF2.
