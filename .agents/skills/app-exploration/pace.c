// ALSA's null card takes and gives samples at any speed; this gives it a 48 kHz
// clock: a buffer that empties with time, so the loop that fills it waits as on
// a card, and an input that fills with time. What the input gives:
//   input 1 (and every odd one)   a pluck a second, by the machine's clock
//   input 2 (and every even one)  the first output as it is heard, as a cable
//                                 from the output to the input would carry it
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <math.h>
#include <stdint.h>
#include <stdlib.h>
#include <time.h>
#define RATE 48000.0
#define KEPT (1 << 18) // frames of the output kept for the input: five seconds
#define PERIOD 1024
#define CAPTURE 1
#define S16 2
#define FLOAT32 14
extern int snd_pcm_get_params(void *, unsigned long *, unsigned long *);
extern int snd_pcm_stream(void *);
extern int snd_pcm_hw_params_malloc(void **);
extern void snd_pcm_hw_params_free(void *);
extern int snd_pcm_hw_params_current(void *, void *);
extern int snd_pcm_hw_params_set_period_size_near(void *, void *, unsigned long *, int *);
extern int snd_pcm_hw_params_get_format(void *, int *);
extern int snd_pcm_hw_params_get_channels(void *, unsigned int *);
static __thread double began, moved; // seconds, frames written or read
static float heard[KEPT];            // the first output, by the frame of the clock
static int64_t heard_at[KEPT];       // which frame each place holds
static double now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec + t.tv_nsec * 1e-9; }
static void rest(double frames) {
    if (frames <= 0) return;
    struct timespec t = {0, (long)(frames / RATE * 1e9) + 20000};
    if (t.tv_nsec > 999999999) t.tv_nsec = 999999999;
    nanosleep(&t, 0);
}
static double held(void) { // frames not yet played
    double fill = moved - (now() - began) * RATE;
    if (began == 0 || fill < 0) { began = now(); moved = 0; return 0; }
    return fill;
}
static double come(unsigned long buf) { // frames captured and not yet read
    double fill = (now() - began) * RATE - moved;
    if (began == 0 || fill > (double)buf) { began = now(); moved = 0; return 0; }
    return fill;
}
static int shape(void *pcm, int *format, unsigned int *channels) {
    void *p = 0;
    if (snd_pcm_hw_params_malloc(&p) < 0) return -1;
    int e = snd_pcm_hw_params_current(pcm, p);
    if (e >= 0) e = snd_pcm_hw_params_get_format(p, format);
    if (e >= 0) e = snd_pcm_hw_params_get_channels(p, channels);
    snd_pcm_hw_params_free(p);
    return e;
}
// The null card takes a period of one frame, and a program then asks for the
// time at each: this one has a desktop's.
int snd_pcm_hw_params(void *pcm, void *params) {
    static int (*real)(void *, void *);
    if (!real) real = dlsym(RTLD_NEXT, "snd_pcm_hw_params");
    unsigned long per = PERIOD;
    int dir = 0;
    snd_pcm_hw_params_set_period_size_near(pcm, params, &per, &dir);
    return real(pcm, params);
}
int snd_pcm_avail_delay(void *pcm, long *avail, long *delay) {
    unsigned long buf = 0, per = 0;
    int e = snd_pcm_get_params(pcm, &buf, &per);
    if (e < 0) return e;
    if (snd_pcm_stream(pcm) == CAPTURE) {
        rest((double)per - come(buf));
        *avail = *delay = (long)come(buf);
        return 0;
    }
    rest(held() - (double)(buf - per));
    double fill = held();
    *avail = (long)(buf - fill); *delay = (long)fill;
    return 0;
}
long snd_pcm_writei(void *pcm, const void *b, unsigned long n) {
    static long (*real)(void *, const void *, unsigned long);
    if (!real) real = dlsym(RTLD_NEXT, "snd_pcm_writei");
    long done = real(pcm, b, n);
    if (done <= 0) return done;
    if (began == 0) began = now();
    int format = -1; unsigned int channels = 0;
    if (shape(pcm, &format, &channels) >= 0 && channels > 0 && (format == S16 || format == FLOAT32)) {
        int64_t at = (int64_t)(began * RATE + moved);
        for (long i = 0; i < done; i++) {
            int64_t k = (at + i) % KEPT;
            heard[k] = format == S16 ? ((const int16_t *)b)[i * channels] / 32768.0f
                                     : ((const float *)b)[i * channels];
            heard_at[k] = at + i;
        }
    }
    moved += done;
    return done;
}
long snd_pcm_readi(void *pcm, void *b, unsigned long n) {
    int format = -1; unsigned int channels = 0;
    int e = shape(pcm, &format, &channels);
    if (e < 0) return e;
    if (format != S16 && format != FLOAT32) return -EINVAL;
    if (began == 0) began = now();
    int64_t at = (int64_t)(began * RATE + moved);
    for (unsigned long i = 0; i < n; i++) {
        int64_t f = at + (int64_t)i;
        double t = (double)(f % (int64_t)RATE) / RATE;
        float pluck = (float)(0.5 * sin(2 * M_PI * 440.0 * t) * exp(-6.0 * t));
        float cable = heard_at[f % KEPT] == f ? heard[f % KEPT] : 0.0f;
        for (unsigned int c = 0; c < channels; c++) {
            float v = c % 2 ? cable : pluck;
            if (format == S16) ((int16_t *)b)[i * channels + c] = (int16_t)(fmaxf(-1, fminf(1, v)) * 32767);
            else ((float *)b)[i * channels + c] = v;
        }
    }
    moved += (double)n;
    return (long)n;
}
