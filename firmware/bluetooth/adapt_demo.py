"""Adapt the installed SDK demo without editing or vendoring the SDK."""
from pathlib import Path
import re
import sys

source, output = map(Path, sys.argv[1:])
demo = source.read_text()


def replace_once(pattern, replacement):
    global demo
    demo, count = re.subn(pattern, replacement, demo, flags=re.DOTALL)
    if count != 1:
        sys.exit(f"Unsupported BTstack demo (expected one match for {pattern!r})")


replace_once(
    r"#ifndef HAVE_BTSTACK_STDIN\s+case\s+BTSTACK_EVENT_STATE:.*?#endif",
    """case BTSTACK_EVENT_STATE:
            radio_ready = btstack_event_state_get_state(packet) == HCI_STATE_WORKING;
            break;""",
)
replace_once(
    r"case GAP_EVENT_INQUIRY_RESULT:.*?(?=\n        default:)",
    """case GAP_EVENT_INQUIRY_RESULT:
            if (inquiry_running) queue_device(packet);
            break;
        case GAP_EVENT_INQUIRY_COMPLETE:
            if (inquiry_running) {
                uint8_t result = gap_event_inquiry_complete_get_status(packet);
                queue_event(result == ERROR_CODE_SUCCESS ? 2 : 6, result);
            }
            inquiry_running = false;
            break;""",
)
replace_once(
    r"(status = a2dp_subevent_signaling_connection_established_get_status\(packet\);)",
    r"\1\n            if (status != ERROR_CODE_SUCCESS) queue_event(6, status);",
)
replace_once(
    r"(case A2DP_SUBEVENT_STREAM_ESTABLISHED:.*?status = a2dp_subevent_stream_established_get_status\(packet\);)",
    r"\1\n            if (status == ERROR_CODE_SUCCESS) queue_connected(address); else queue_event(6, status);",
)
replace_once(
    r"(media_tracker\.stream_opened = 1;)\s+status = a2dp_source_start_stream\(media_tracker.a2dp_cid, media_tracker.local_seid\);",
    r"\1",
)
replace_once(r'#include "mods/mod.h"', "")
# Match the supported SD format during A2DP negotiation.
replace_once(r" \| \(AVDTP_SBC_48000 << 4\)", "")
for case, event in (
    ("STREAM_STARTED", "stream_running = true; if (!pcm_mode) queue_event(4, 1);"),
    ("STREAM_SUSPENDED", "stream_running = false; if (!pcm_mode) queue_event(4, 0);"),

    ("COMMAND_REJECTED", "if (pcm_mode) pcm_failed = true; queue_event(6, ERROR_CODE_COMMAND_DISALLOWED);"),
):
    if case == "COMMAND_REJECTED" and f"case A2DP_SUBEVENT_{case}:" not in demo:
        continue
    replace_once(rf"(case A2DP_SUBEVENT_{case}:)", rf"\1\n            {event}")

replace_once(
    r"(case A2DP_SUBEVENT_STREAM_RELEASED:.*?if \(cid == media_tracker.a2dp_cid\) \{)",
    r"\1\n                stream_running = false; pcm_reset(); queue_event(5, 0);",
)
replace_once(
    r"(case A2DP_SUBEVENT_SIGNALING_CONNECTION_RELEASED:.*?if \(cid == media_tracker.a2dp_cid\) \{)",
    r"\1\n                stream_running = false; media_tracker.stream_opened = 0; pcm_reset(); queue_event(5, 0);",
)
replace_once(
    r"(static void produce_audio\(int16_t \* pcm_buffer, int num_samples\)\{)",
    r"\1\n    if (pcm_mode) { produce_pcm(pcm_buffer, num_samples); return; }",
)
output.write_text(demo)
