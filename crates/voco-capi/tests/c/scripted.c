#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "voco.h"

#define CHECK(cond)                                                          \
    do {                                                                     \
        if (!(cond)) {                                                       \
            fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__, __LINE__, \
                    #cond);                                                  \
            return 1;                                                        \
        }                                                                    \
    } while (0)

static char *read_file(const char *path, size_t *len) {
    FILE *f = fopen(path, "rb");
    if (!f) return NULL;
    fseek(f, 0, SEEK_END);
    long n = ftell(f);
    fseek(f, 0, SEEK_SET);
    char *buf = malloc((size_t)n + 1);
    if (buf && fread(buf, 1, (size_t)n, f) != (size_t)n) {
        free(buf);
        buf = NULL;
    }
    fclose(f);
    if (buf) {
        buf[n] = '\0';
        *len = (size_t)n;
    }
    return buf;
}

int main(int argc, char **argv) {
    CHECK(argc == 2);
    CHECK(voco_abi_version() == VOCO_ABI_VERSION);

    size_t golden_len = 0;
    char *golden = read_file(argv[1], &golden_len);
    CHECK(golden != NULL);

    voco_session_options opts = {sizeof(voco_session_options), 0};
    voco_session *session = NULL;
    CHECK(voco_session_new_scripted(&opts, &session) == VOCO_OK);
    CHECK(session != NULL);

    float samples[160] = {0};
    for (int i = 0; i < 3; i++) {
        CHECK(voco_session_feed_audio(session, samples, 160, 16000) == VOCO_OK);
    }
    CHECK(voco_session_finish_input(session) == VOCO_OK);
    CHECK(voco_session_feed_audio(session, samples, 160, 16000) ==
          VOCO_ERR_BAD_STATE);
    CHECK(strlen(voco_last_error(session)) > 0);

    char *log = calloc(golden_len + 1, 1);
    CHECK(log != NULL);
    size_t used = 0;
    char event[4096];
    size_t len = 0;
    int code;
    while ((code = voco_session_next_event(session, event, sizeof event,
                                           &len)) == VOCO_OK) {
        CHECK(used + len + 1 <= golden_len);
        memcpy(log + used, event, len);
        log[used + len] = '\n';
        used += len + 1;
    }
    CHECK(code == VOCO_NO_EVENT);
    CHECK(used == golden_len);
    CHECK(memcmp(log, golden, golden_len) == 0);

    float audio[272];
    CHECK(voco_session_read_audio(session, 0, audio, 272, &len) == VOCO_OK);
    CHECK(len == 272);

    CHECK(voco_session_cancel(session) == VOCO_OK);
    CHECK(voco_session_next_event(session, event, sizeof event, &len) ==
          VOCO_NO_EVENT);

    voco_session_free(session);
    free(log);
    free(golden);
    puts("ok");
    return 0;
}
