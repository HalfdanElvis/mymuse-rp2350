#include <stdio.h>
#include <string.h>

#include "pico/stdlib.h"
#include "pico/cyw43_arch.h"
#include "hardware/clocks.h"
#include "btstack_config.h"
#include "btstack.h"
#include "btstack_tlv.h"

#undef HAVE_BTSTACK_STDIN
#undef ENABLE_MODPLAYER
#undef BTSTACK_FILE__

typedef struct {
    uint8_t kind;
    uint8_t code;
    uint8_t address[6];
    uint8_t name[64];
} menu_event;

enum { EVENT_CAPACITY = 40 };
static menu_event events[EVENT_CAPACITY];
static unsigned read_index, event_count;
static bool radio_ready, inquiry_running;

static void push_event(menu_event event) {
    if (event_count == EVENT_CAPACITY) return;
    events[(read_index + event_count) % EVENT_CAPACITY] = event;
    ++event_count;
}

static void queue_event(uint8_t kind, uint8_t code) {
    push_event((menu_event){.kind = kind, .code = code});
}

static uint8_t connected_address[6];

static void queue_connected(const uint8_t *address) {
    menu_event event = {.kind = 3};
    memcpy(event.address, address, sizeof(event.address));
    memcpy(connected_address, event.address, sizeof(connected_address));
    push_event(event);
}

static void queue_device(const uint8_t *packet) {
    // Reserve room for connection and scan-completion events.
    if (event_count >= EVENT_CAPACITY - 4) return;
    menu_event event = {.kind = 1};
    gap_event_inquiry_result_get_bd_addr(packet, event.address);
    if (gap_event_inquiry_result_get_name_available(packet)) {
        size_t length = gap_event_inquiry_result_get_name_len(packet);
        if (length > sizeof(event.name)) length = sizeof(event.name);
        memcpy(event.name, gap_event_inquiry_result_get_name(packet), length);
    }
    push_event(event);
}

// Only the main loop reads SD. BTstack's callback drains already buffered PCM.
static uint8_t pcm_ring[32768];
static size_t pcm_read, pcm_used;
static uint32_t pcm_consumed, pcm_underruns;
static bool pcm_input_complete;
static bool pcm_mode, pcm_paused, pcm_active, pcm_failed, stream_running;
static bool bluetooth_initialized;

static void pcm_reset(void) {
    pcm_mode = false;
    pcm_active = false;
    pcm_failed = false;
    pcm_paused = false;
    pcm_read = 0;
    pcm_used = 0;
    pcm_consumed = 0;
    pcm_underruns = 0;
    pcm_input_complete = false;
}

static void produce_pcm(int16_t *samples, int frames) {
    uint8_t *output = (uint8_t *)samples;
    size_t bytes = (size_t)frames * 4;
    size_t count = pcm_paused ? 0 : MIN(bytes, pcm_used);
    if (!pcm_paused && !pcm_input_complete && count < bytes) {
        pcm_underruns += (uint32_t)((bytes - count) / 4);
    }
    size_t first = MIN(count, sizeof(pcm_ring) - pcm_read);
    memcpy(output, pcm_ring + pcm_read, first);
    memcpy(output + first, pcm_ring, count - first);
    memset(output + count, 0, bytes - count);
    pcm_read = (pcm_read + count) % sizeof(pcm_ring);
    pcm_used -= count;
    pcm_consumed += count;
}

#include "mymuse_a2dp.c"

extern _Noreturn void mymuse_main(void);

int main(void) {
    stdio_init_all();
    mymuse_main();
}

uint32_t sdk_system_hz(void) { return clock_get_hz(clk_sys); }
uint32_t sdk_peripheral_hz(void) { return clock_get_hz(clk_peri); }
uint64_t sdk_time_us(void) { return time_us_64(); }
void sdk_sleep_us(uint32_t us) { sleep_us(us); }
void sdk_log(const uint8_t *text, size_t len) { fwrite(text, 1, len, stdout); }

bool mymuse_bt_init(void) {
    int status = cyw43_arch_init();
    if (status != PICO_OK) {
        printf("Bluetooth radio init failed: %d\n", status);
        return false;
    }
    cyw43_arch_lwip_begin();
    status = btstack_main(0, NULL);
    if (status == 0) {
        gap_discoverable_control(0);
        gap_set_local_name("MyMuse");
    }
    cyw43_arch_lwip_end();
    bluetooth_initialized = status == 0;
    return bluetooth_initialized;
}

bool mymuse_bt_ready(void) {
    cyw43_arch_lwip_begin();
    bool ready = radio_ready;
    cyw43_arch_lwip_end();
    return ready;
}

uint8_t mymuse_bt_command(uint8_t kind, const uint8_t *address) {
    uint8_t status = ERROR_CODE_COMMAND_DISALLOWED;
    cyw43_arch_lwip_begin();
    if (radio_ready) {
        switch (kind) {
        case 1:
            if (inquiry_running) {
                status = ERROR_CODE_SUCCESS;
                break;
            }
            status = gap_inquiry_start(6);
            inquiry_running = status == ERROR_CODE_SUCCESS;
            break;
        case 2:
            if (inquiry_running) break;
            if (media_tracker.stream_opened &&
                memcmp(connected_address, address, sizeof(connected_address)) == 0) {
                queue_connected(connected_address);
                status = ERROR_CODE_SUCCESS;
                break;
            }
            memcpy(device_addr, address, sizeof(device_addr));
            status = a2dp_source_establish_stream(device_addr, &media_tracker.a2dp_cid);
            break;
        case 3:
            if (pcm_active) break;
            if (pcm_mode && stream_running) {
                pcm_reset();
                status = ERROR_CODE_SUCCESS;
                queue_event(4, 1);
            } else {
                pcm_reset();
                status = a2dp_source_start_stream(media_tracker.a2dp_cid, media_tracker.local_seid);
            }
            break;
        case 4:
            if (pcm_mode) break;
            status = a2dp_source_pause_stream(media_tracker.a2dp_cid, media_tracker.local_seid);
            break;
        case 5:
            status = a2dp_source_disconnect(media_tracker.a2dp_cid);
            break;
        }
    }
    cyw43_arch_lwip_end();
    return status;
}

bool mymuse_bt_event(menu_event *event) {
    cyw43_arch_lwip_begin();
    bool available = event_count != 0;
    if (available) {
        *event = events[read_index];
        read_index = (read_index + 1) % EVENT_CAPACITY;
        --event_count;
    }
    cyw43_arch_lwip_end();
    return available;
}

uint32_t mymuse_pcm_rate(void) {
    if (!bluetooth_initialized) return 0;
    cyw43_arch_lwip_begin();
    uint32_t rate = media_tracker.stream_opened ? current_sample_rate : 0;
    cyw43_arch_lwip_end();
    return rate;
}

bool mymuse_pcm_prepare(void) {
    cyw43_arch_lwip_begin();
    bool connected = media_tracker.stream_opened;
    if (connected) {
        pcm_reset();
        pcm_mode = true;
        pcm_active = true;
        if (stream_running) queue_event(4, 0);
    }
    cyw43_arch_lwip_end();
    return connected;
}

bool mymuse_pcm_start(void) {
    cyw43_arch_lwip_begin();
    bool success = pcm_mode && media_tracker.stream_opened;
    if (success && !stream_running) {
        success = a2dp_source_start_stream(media_tracker.a2dp_cid, media_tracker.local_seid)
            == ERROR_CODE_SUCCESS;
    }
    cyw43_arch_lwip_end();
    return success;
}

void mymuse_pcm_pause(bool pause) {
    cyw43_arch_lwip_begin();
    pcm_paused = pause;
    cyw43_arch_lwip_end();
}

void mymuse_pcm_flush(void) {
    cyw43_arch_lwip_begin();
    pcm_read = pcm_used = pcm_consumed = pcm_underruns = 0;
    pcm_input_complete = false;
    pcm_paused = true;
    cyw43_arch_lwip_end();
}

size_t mymuse_pcm_space(void) {
    cyw43_arch_lwip_begin();
    size_t space = sizeof(pcm_ring) - pcm_used;
    cyw43_arch_lwip_end();
    return space;
}

bool mymuse_pcm_write(const uint8_t *data, size_t size, bool last) {
    cyw43_arch_lwip_begin();
    bool success = pcm_mode && size <= sizeof(pcm_ring) - pcm_used;
    if (success) {
        size_t offset = (pcm_read + pcm_used) % sizeof(pcm_ring);
        size_t first = MIN(size, sizeof(pcm_ring) - offset);
        memcpy(pcm_ring + offset, data, first);
        memcpy(pcm_ring, data + first, size - first);
        pcm_used += size;
        pcm_input_complete = last;
    }
    cyw43_arch_lwip_end();
    return success;
}

uint32_t mymuse_pcm_position(void) {
    cyw43_arch_lwip_begin();
    uint32_t consumed = pcm_consumed;
    cyw43_arch_lwip_end();
    return consumed;
}

void mymuse_pcm_finish(void) {
    cyw43_arch_lwip_begin();
    pcm_active = false;
    pcm_paused = true;
    cyw43_arch_lwip_end();
}

bool mymuse_pcm_failed(void) {
    cyw43_arch_lwip_begin();
    bool failed = pcm_failed;
    cyw43_arch_lwip_end();
    return failed;
}

uint32_t mymuse_pcm_take_underruns(void) {
    if (!bluetooth_initialized) return 0;
    cyw43_arch_lwip_begin();
    uint32_t missing = pcm_underruns;
    pcm_underruns = 0;
    cyw43_arch_lwip_end();
    return missing;
}

extern void mymuse_dpad_sample(uint32_t pressed, uint64_t now_ms);

static bool sample_dpad(struct repeating_timer *timer) {
    (void)timer;
    // Active-low D-pad on GPIO 0 through 4, configured by the Rust player.
    mymuse_dpad_sample(~gpio_get_all() & 0x1fu, time_us_64() / 1000);
    return true;
}

bool mymuse_dpad_start(void) {
    static struct repeating_timer timer;
    return add_repeating_timer_ms(-2, sample_dpad, NULL, &timer);
}

// MyMuse's list uses one app-specific TLV alongside BTstack's pairing keys.
#define MYMUSE_SAVED_DEVICES_TAG UINT32_C(0x4D4D4254)

int32_t mymuse_bt_read_saved(uint8_t *data, size_t capacity) {
    const btstack_tlv_t *tlv;
    void *context;
    cyw43_arch_lwip_begin();
    btstack_tlv_get_instance(&tlv, &context);
    int32_t size = tlv ? tlv->get_tag(context, MYMUSE_SAVED_DEVICES_TAG, data, capacity) : -1;
    cyw43_arch_lwip_end();
    return size;
}

int32_t mymuse_bt_write_saved(const uint8_t *data, size_t size) {
    const btstack_tlv_t *tlv;
    void *context;
    cyw43_arch_lwip_begin();
    btstack_tlv_get_instance(&tlv, &context);
    int32_t result = tlv ? tlv->store_tag(context, MYMUSE_SAVED_DEVICES_TAG, data, size) : -1;
    cyw43_arch_lwip_end();
    return result;
}
