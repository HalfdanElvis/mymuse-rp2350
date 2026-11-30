#include <stdbool.h>
#include <stdint.h>
#include <string.h>

#define DR_MP3_NO_STDIO
#define DR_MP3_NO_SIMD
#define DR_MP3_IMPLEMENTATION
#include "dr_mp3.h"

#define DR_FLAC_NO_OGG
#define DR_FLAC_NO_STDIO
#define DR_FLAC_NO_SIMD
#define DR_FLAC_IMPLEMENTATION
#include "dr_flac.h"

extern void *mymuse_decoder_alloc(size_t size, void *context);
extern void *mymuse_decoder_realloc(void *ptr, size_t size, void *context);
extern void mymuse_decoder_free(void *ptr, void *context);

static const drmp3_allocation_callbacks mp3_alloc = {
    NULL, mymuse_decoder_alloc, mymuse_decoder_realloc, mymuse_decoder_free
};
static const drflac_allocation_callbacks flac_alloc = {
    NULL, mymuse_decoder_alloc, mymuse_decoder_realloc, mymuse_decoder_free
};

typedef struct {
    void *context;
    size_t (*read)(void *, void *, size_t);
    bool (*seek)(void *, int, int);
    bool (*tell)(void *, int64_t *);
} audio_io;

enum { MP3_SEEK_POINTS = 128, MP3_PREROLL = 8 };

typedef struct {
    audio_io io;
    drmp3 *mp3;
    drflac *flac;
    drmp3_seek_point *points;
    uint32_t point_count;
    uint64_t indexed_frame;
} decoder;

static size_t read_audio(void *context, void *buffer, size_t length) {
    decoder *d = context;
    return d->io.read(d->io.context, buffer, length);
}

static drmp3_bool32 seek_mp3(void *context, int offset, drmp3_seek_origin origin) {
    decoder *d = context;
    if (origin == DRMP3_SEEK_SET) return d->io.seek(d->io.context, offset, 0);
    if (origin == DRMP3_SEEK_CUR) return d->io.seek(d->io.context, offset, 1);
    if (origin == DRMP3_SEEK_END) return d->io.seek(d->io.context, offset, 2);
    return 0;
}

static drflac_bool32 seek_flac(void *context, int offset, drflac_seek_origin origin) {
    decoder *d = context;
    if (origin == DRFLAC_SEEK_SET) return d->io.seek(d->io.context, offset, 0);
    if (origin == DRFLAC_SEEK_CUR) return d->io.seek(d->io.context, offset, 1);
    if (origin == DRFLAC_SEEK_END) return d->io.seek(d->io.context, offset, 2);
    return 0;
}

static drmp3_bool32 tell_mp3(void *context, drmp3_int64 *offset) {
    decoder *d = context;
    int64_t position;
    if (!d->io.tell(d->io.context, &position)) return 0;
    *offset = position;
    return 1;
}

static drflac_bool32 tell_flac(void *context, drflac_int64 *offset) {
    decoder *d = context;
    int64_t position;
    if (!d->io.tell(d->io.context, &position)) return 0;
    *offset = position;
    return 1;
}

decoder *mymuse_decoder_open(const audio_io *io, bool flac, uint32_t *rate,
                             uint32_t *channels, uint64_t *frames) {
    decoder *d = mymuse_decoder_alloc(sizeof(*d), NULL);
    if (!d) return NULL;
    *d = (decoder){.io = *io};
    if (flac) {
        d->flac = drflac_open(read_audio, seek_flac, tell_flac, d, &flac_alloc);
        if (d->flac) {
            *rate = d->flac->sampleRate;
            *channels = d->flac->channels;
            *frames = d->flac->totalPCMFrameCount;
            return d;
        }
    } else {
        d->mp3 = mymuse_decoder_alloc(sizeof(*d->mp3), NULL);
        if (d->mp3 && drmp3_init(d->mp3, read_audio, seek_mp3, tell_mp3, NULL, d, &mp3_alloc)) {
            *rate = d->mp3->sampleRate;
            *channels = d->mp3->channels;
            *frames = d->mp3->totalPCMFrameCount;
            return d;
        }
        mymuse_decoder_free(d->mp3, NULL);
    }
    mymuse_decoder_free(d, NULL);
    return NULL;
}

size_t mymuse_decoder_read(decoder *d, int16_t *samples, size_t frames) {
    return d->flac ? drflac_read_pcm_frames_s16(d->flac, frames, samples)
                   : drmp3_read_pcm_frames_s16(d->mp3, frames, samples);
}

// dr_mp3's normal unindexed seek synthesizes every skipped frame. Its
// header-only mode lets us index compressed bytes without decoding audio.
static bool index_mp3(decoder *d, uint64_t target) {
    drmp3 *mp3 = d->mp3;
    if (target <= d->indexed_frame) return true;
    if (!d->points) {
        d->points = mymuse_decoder_alloc(sizeof(*d->points) * MP3_SEEK_POINTS, NULL);
        if (!d->points) return false;
    }

    uint64_t frame = 0;
    uint64_t offset = mp3->streamStartOffset;
    if (d->point_count != 0) {
        drmp3_seek_point *point = &d->points[d->point_count - 1];
        offset = point->seekPosInBytes;
        frame = point->pcmFrameIndex - point->mp3FramesToDiscard * 1152u;
    }
    if (!drmp3__on_seek_64(mp3, offset, DRMP3_SEEK_SET)) return false;
    drmp3_reset(mp3);

    uint64_t offsets[MP3_PREROLL];
    unsigned history = 0;
    // Spread checkpoints over the file, keeping room for long tracks.
    uint64_t spacing = mp3->sampleRate * 2u;
    if (mp3->totalPCMFrameCount != DRMP3_UINT64_MAX) {
        uint64_t even_spacing = mp3->totalPCMFrameCount / (MP3_SEEK_POINTS - 1);
        if (even_spacing > spacing) spacing = even_spacing;
    }
    while (frame <= target) {
        drmp3dec_frame_info info;
        uint32_t samples = drmp3_decode_next_frame_ex(mp3, NULL, &info, NULL);
        // The firmware accepts 44.1 kHz MPEG-1 Layer III tracks.
        if (samples != 1152 || info.sample_rate != (int)mp3->sampleRate) {
            return false;
        }
        uint64_t next_offset = mp3->streamCursor - mp3->dataSize;
        uint64_t frame_offset = next_offset - info.frame_bytes;
        unsigned ring_index = history % MP3_PREROLL;
        if (history >= MP3_PREROLL) {
            drmp3_seek_point point = {
                .seekPosInBytes = offsets[ring_index],
                .pcmFrameIndex = frame,
                .mp3FramesToDiscard = MP3_PREROLL,
                .pcmFramesToDiscard = 0
            };
            bool last_before_target = target - frame < samples;
            bool spaced = d->point_count == 0 ||
                frame >= d->points[d->point_count - 1].pcmFrameIndex + spacing;
            if (spaced || last_before_target) {
                // Keep the index sorted and reserve the final slot for the latest target.
                if (d->point_count == 0 || frame > d->points[d->point_count - 1].pcmFrameIndex) {
                    unsigned slot = d->point_count < MP3_SEEK_POINTS
                        ? d->point_count++ : MP3_SEEK_POINTS - 1;
                    d->points[slot] = point;
                }
            }
        }
        offsets[ring_index] = frame_offset;
        ++history;
        frame += samples;
    }
    d->indexed_frame = frame - 1;
    return true;
}

bool mymuse_decoder_seek(decoder *d, uint64_t frame) {
    if (d->flac) return drflac_seek_to_pcm_frame(d->flac, frame);
    drmp3 *mp3 = d->mp3;
    uint64_t target = frame + mp3->delayInPCMFrames;
    if (frame && index_mp3(d, target) && d->point_count) {
        drmp3_bind_seek_table(mp3, d->point_count, d->points);
    } else {
        // Restore a valid decoder cursor if a scan encountered an unusual frame.
        drmp3_bind_seek_table(mp3, 0, NULL);
        if (!drmp3_seek_to_pcm_frame(mp3, 0)) return false;
    }
    return drmp3_seek_to_pcm_frame(mp3, frame);
}

void mymuse_decoder_close(decoder *d) {
    if (d->flac) drflac_close(d->flac);
    if (d->mp3) {
        drmp3_uninit(d->mp3);
        mymuse_decoder_free(d->mp3, NULL);
    }
    mymuse_decoder_free(d->points, NULL);
    mymuse_decoder_free(d, NULL);
}
