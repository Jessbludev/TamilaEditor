#include <stdint.h>

typedef void (*tamila_fill)(void *user, float *out, uint32_t frames);

/* Abre el dispositivo por defecto (mono f32) y lo arranca. NULL si falla.
   null_backend = 1 usa el backend nulo de miniaudio (pruebas sin tarjeta). */
void *tamila_dev_open(uint32_t rate, tamila_fill fill, void *user, int null_backend);
/* Detiene el callback antes de devolver. */
void tamila_dev_close(void *dev);
void tamila_dev_sleep(uint32_t ms);
