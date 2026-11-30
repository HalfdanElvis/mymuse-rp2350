# MyMuse with Bluetooth on Waveshare RP2350B-Plus-W

Build with the Pico SDK and pico-examples checkouts used for the standalone A2DP test.

```bash
./firmware/bluetooth/build.sh ../pico-sdk ../pico-examples /tmp/mymuse-gui-bt-build
```

Flash the printed `mymuse_bluetooth.uf2` through BOOT mode.
With the headphones in pairing mode, open **Settings → Bluetooth**, select
**Scan for devices**, wait for the scan to finish, and select the headphones.
After the first successful connection, the device is saved to onboard flash.
Select it below **Scan for devices** to reconnect after a reboot.
After **Connected** appears, select **Play test tone**. The same row pauses it.
**Disconnect** closes the connection. Test and connection logs go to USB serial.

The SDK owns startup, system clocks, USB serial, and the CYW43/BTstack
background worker. The Rust player handles display, SD access, navigation, and
converting Bluetooth commands and events across the C interface. The headset test can stream a generated tone, and the player can stream
16-bit stereo PCM WAV at 44.1 kHz from the SD card.

## Play a track from SD

Prepare a track with FFmpeg and copy it to the SD card:

```bash
ffmpeg -i input.mp3 -ar 44100 -ac 2 -c:a pcm_s16le track.wav
```

Reboot with the card inserted, connect the headphones in Settings, and select
the track under Songs. Hold the center button to pause or resume. Tap left or
right to restart or switch tracks, or hold either direction to seek. USB serial
reports connection, file format, and read errors.
