/* Prueba de humo desde C real: compila contra include/tamila.h y enlaza libtamila.a. */
#include <stdio.h>
#include <string.h>
#include "tamila.h"

static int check(int rc, const char *what) {
    if (rc != TAMILA_OK) {
        char msg[256];
        tamila_last_error(msg, sizeof msg);
        fprintf(stderr, "FALLO %s (%d): %s\n", what, rc, msg);
        return 1;
    }
    return 0;
}

int main(int argc, char **argv) {
    if (argc < 2) return 2;
    uint8_t h[TAMILA_HASH_LEN];
    if (check(tamila_b3_hash((const uint8_t *)"abc", 3, h), "b3")) return 1;
    static const uint8_t want[4] = {0x64, 0x37, 0xb3, 0xac}; /* BLAKE3("abc") empieza por 6437b3ac */
    if (memcmp(h, want, 4) != 0) { fprintf(stderr, "hash inesperado\n"); return 1; }

    TamilaPack *p = NULL;
    if (check(tamila_pack_open(argv[1], &p), "open")) return 1;
    if (tamila_pack_entry_count(p) != 1) { fprintf(stderr, "se esperaba 1 entrada\n"); return 1; }
    TamilaBuffer buf;
    if (check(tamila_pack_read(p, "hello.txt", &buf), "read")) return 1;
    printf("%.*s\n", (int)buf.len, (const char *)buf.ptr);
    tamila_buffer_free(buf);
    if (check(tamila_pack_verify(p), "verify")) return 1;
    if (tamila_pack_read(p, "nope", &buf) != TAMILA_ERR_NOT_FOUND) { fprintf(stderr, "se esperaba NOT_FOUND\n"); return 1; }
    tamila_pack_free(p);
    printf("version %s OK\n", tamila_version());
    return 0;
}
