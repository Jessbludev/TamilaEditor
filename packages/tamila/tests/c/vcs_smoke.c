/* Prueba de humo del VCS desde C: init, status, commit, tag, checkout, log, eventos, fsck. */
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
#define CHECK(call) do { if (check((call), #call)) return 1; } while (0)
#define EXPECT(cond, msg) do { if (!(cond)) { fprintf(stderr, "FALLO: %s\n", msg); return 1; } } while (0)

static int write_file(const char *dir, const char *name, const char *content) {
    char p[1024];
    snprintf(p, sizeof p, "%s/%s", dir, name);
    FILE *f = fopen(p, "wb");
    if (!f) return 1;
    fputs(content, f);
    return fclose(f);
}
static int file_equals(const char *dir, const char *name, const char *want) {
    char p[1024], buf[64] = {0};
    snprintf(p, sizeof p, "%s/%s", dir, name);
    FILE *f = fopen(p, "rb");
    if (!f) return 0;
    size_t n = fread(buf, 1, sizeof buf - 1, f);
    fclose(f);
    return n == strlen(want) && memcmp(buf, want, n) == 0;
}

int main(int argc, char **argv) {
    if (argc < 2) return 2;
    const char *dir = argv[1];
    TamilaRepo *r = NULL;
    CHECK(tamila_vcs_init(dir, &r));
    CHECK(tamila_vcs_set_author(r, "c-test"));

    EXPECT(write_file(dir, "a.txt", "one") == 0, "escribir a.txt");
    TamilaChangeList *cl = NULL;
    CHECK(tamila_vcs_status(r, &cl));
    EXPECT(tamila_vcs_change_list_len(cl) == 1, "1 cambio");
    TamilaChangeInfo ci;
    CHECK(tamila_vcs_change_list_get(cl, 0, &ci));
    EXPECT(ci.kind == 0 && ci.path_len == 5 && memcmp(ci.path_ptr, "a.txt", 5) == 0, "a.txt añadido");
    EXPECT(tamila_vcs_change_list_get(cl, 7, &ci) == TAMILA_ERR_OUT_OF_RANGE, "índice fuera de rango");
    tamila_vcs_change_list_free(cl);

    uint8_t id[32];
    CHECK(tamila_vcs_commit(r, "first", id));
    CHECK(tamila_vcs_tag(r, "v1", NULL));
    EXPECT(tamila_vcs_tag(r, "v1", NULL) == TAMILA_ERR_EXISTS, "tags inmutables");
    EXPECT(tamila_vcs_commit(r, "again", NULL) == TAMILA_ERR_NOTHING_TO_COMMIT, "nada que confirmar");

    EXPECT(write_file(dir, "a.txt", "two") == 0, "reescribir a.txt");
    CHECK(tamila_vcs_commit(r, "second", NULL));

    TamilaLogList *log = NULL;
    CHECK(tamila_vcs_log(r, 10, &log));
    EXPECT(tamila_vcs_log_len(log) == 2, "log de 2");
    TamilaLogEntry le;
    CHECK(tamila_vcs_log_get(log, 0, &le));
    EXPECT(le.message_len == 6 && memcmp(le.message_ptr, "second", 6) == 0 && le.parent_count == 1, "último commit");
    tamila_vcs_log_free(log);

    uint64_t written = 0, removed = 0;
    CHECK(tamila_vcs_checkout(r, "v1", 0, &written, &removed));
    EXPECT(written == 1 && removed == 0, "checkout escribe 1 archivo");
    EXPECT(file_equals(dir, "a.txt", "one"), "a.txt restaurado");
    EXPECT(tamila_vcs_checkout(r, "no-existe", 0, NULL, NULL) == TAMILA_ERR_UNKNOWN_REV, "revisión desconocida");

    EXPECT(write_file(dir, "a.txt", "sucio") == 0, "ensuciar");
    EXPECT(tamila_vcs_checkout(r, "main", 0, NULL, NULL) == TAMILA_ERR_DIRTY, "cambios sin confirmar bloquean");
    CHECK(tamila_vcs_checkout(r, "main", 1, NULL, NULL));
    EXPECT(file_equals(dir, "a.txt", "two"), "a.txt en main");

    TamilaBuffer buf;
    CHECK(tamila_vcs_read_file(r, "v1", "a.txt", &buf));
    EXPECT(buf.len == 3 && memcmp(buf.ptr, "one", 3) == 0, "contenido en v1");
    tamila_buffer_free(buf);

    int commits = 0, events = 0;
    TamilaVcsEvent ev;
    while (tamila_vcs_poll_event(r, &ev) == 1) { events++; if (ev.kind == TAMILA_VCS_EVENT_COMMIT_CREATED) commits++; }
    EXPECT(commits == 2 && events >= 5, "eventos de commit y refs");
    EXPECT(tamila_vcs_poll_event(r, &ev) == 0, "cola vacía");

    CHECK(tamila_vcs_fsck(r));
    tamila_vcs_free(r);

    /* reabrir */
    CHECK(tamila_vcs_open(dir, &r));
    uint8_t head[32], has = 0;
    CHECK(tamila_vcs_head(r, head, &has));
    EXPECT(has == 1, "HEAD con commit");
    tamila_vcs_free(r);
    printf("vcs OK\n");
    return 0;
}
