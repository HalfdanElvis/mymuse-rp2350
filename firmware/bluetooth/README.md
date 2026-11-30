# MyMuse with Bluetooth on Waveshare RP2350B-Plus-W

Build with the Pico SDK and pico-examples checkouts used for the standalone A2DP test.

```bash
./firmware/bluetooth/build.sh ../pico-sdk ../pico-examples /tmp/mymuse-gui-bt-build
```

Flash the printed `mymuse_bluetooth.uf2` through BOOT mode.
With the headphones in pairing mode, open **Settings → Bluetooth**, select
**Scan for devices**, wait for the scan to finish, and select the headphones.
After **Connected** appears, select **Play test tone**. The same row pauses it.
**Disconnect** closes the connection. Test and connection logs go to USB serial.

The SDK owns startup, system clocks, USB serial, and the CYW43/BTstack
background worker. The Rust player handles display, SD access, navigation, and
converting Bluetooth commands and events across the C interface. The headset
test streams a generated tone. SD music playback still uses the existing stub.
