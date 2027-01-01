#define _POSIX_C_SOURCE 200809L
#define MINIAUDIO_IMPLEMENTATION
#define MA_NO_DECODING
#define MA_NO_ENCODING
#define MA_NO_GENERATION
#define MA_NO_RESOURCE_MANAGER
#define MA_NO_NODE_GRAPH
#define MA_NO_ENGINE
#include "miniaudio.h"
#include "device.h"
#include <stdlib.h>

typedef struct {
    ma_context context;
    ma_device device;
    tamila_fill fill;
    void *user;
} dev_t_;

static void on_data(ma_device *device, void *out, const void *in, ma_uint32 frames) {
    dev_t_ *d = device->pUserData;
    (void)in;
    d->fill(d->user, out, frames);
}

void *tamila_dev_open(uint32_t rate, tamila_fill fill, void *user, int null_backend) {
    const ma_backend null_only[] = {ma_backend_null};
    dev_t_ *d = calloc(1, sizeof *d);
    if (!d) return NULL;
    d->fill = fill;
    d->user = user;
    if (ma_context_init(null_backend ? null_only : NULL, null_backend ? 1 : 0, NULL, &d->context) != MA_SUCCESS) {
        free(d);
        return NULL;
    }
    ma_device_config config = ma_device_config_init(ma_device_type_playback);
    config.playback.format = ma_format_f32;
    config.playback.channels = 1;
    config.sampleRate = rate;
    config.dataCallback = on_data;
    config.pUserData = d;
    if (ma_device_init(&d->context, &config, &d->device) != MA_SUCCESS) {
        ma_context_uninit(&d->context);
        free(d);
        return NULL;
    }
    if (ma_device_start(&d->device) != MA_SUCCESS) {
        tamila_dev_close(d);
        return NULL;
    }
    return d;
}

void tamila_dev_close(void *dev) {
    dev_t_ *d = dev;
    ma_device_uninit(&d->device);
    ma_context_uninit(&d->context);
    free(d);
}

void tamila_dev_sleep(uint32_t ms) {
    ma_sleep(ms);
}
