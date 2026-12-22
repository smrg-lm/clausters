// ALSA's null output takes samples at any speed; this gives it a 48 kHz clock:
// a buffer that empties with time, so the loop that fills it waits as on a card.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <time.h>
#include <errno.h>
extern int snd_pcm_get_params(void *, unsigned long *, unsigned long *);
static __thread double began, written; // seconds, frames
static double now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec + t.tv_nsec * 1e-9; }
static double held(void) { // frames not yet played
    double fill = written - (now() - began) * 48000.0;
    if (began == 0 || fill < 0) { began = now(); written = 0; return 0; }
    return fill;
}
int snd_pcm_avail_delay(void *pcm, long *avail, long *delay) {
    unsigned long buf = 0, per = 0;
    int e = snd_pcm_get_params(pcm, &buf, &per);
    if (e < 0) return e;
    double fill = held();
    double over = fill - (double)(buf - per);
    if (over > 0) {
        struct timespec t = {0, (long)(over / 48000.0 * 1e9) + 20000};
        if (t.tv_nsec > 999999999) t.tv_nsec = 999999999;
        nanosleep(&t, 0);
        fill = held();
    }
    *avail = (long)(buf - fill); *delay = (long)fill;
    return 0;
}
long snd_pcm_writei(void *pcm, const void *b, unsigned long n) {
    static long (*real)(void *, const void *, unsigned long);
    if (!real) real = dlsym(RTLD_NEXT, "snd_pcm_writei");
    long done = real(pcm, b, n);
    if (done > 0) { if (began == 0) began = now(); written += done; }
    return done;
}
