#include <stdio.h>
#include <string.h>

#include "pico/stdlib.h"
#include "pico/cyw43_arch.h"
#include "hardware/clocks.h"
#include "btstack_config.h"
#include "btstack.h"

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
    return status == 0;
}

uint8_t mymuse_bt_command(uint8_t kind, const uint8_t *address) {
    uint8_t status = ERROR_CODE_COMMAND_DISALLOWED;
    cyw43_arch_lwip_begin();
    if (radio_ready) {
        switch (kind) {
        case 1:
            status = gap_inquiry_start(6);
            inquiry_running = status == ERROR_CODE_SUCCESS;
            break;
        case 2:
            memcpy(device_addr, address, sizeof(device_addr));
            status = a2dp_source_establish_stream(device_addr, &media_tracker.a2dp_cid);
            break;
        case 3:
            status = a2dp_source_start_stream(media_tracker.a2dp_cid, media_tracker.local_seid);
            break;
        case 4:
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
