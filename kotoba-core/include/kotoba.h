#ifndef KOTOBA_H
#define KOTOBA_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct Kotoba Kotoba;
typedef struct KotobaVad KotobaVad;

/* Serialize calls for each handle, including free. Use only live handles from
 * this library. All strings are UTF-8. Inputs are borrowed for one call.
 * Optional char ** outputs point to distinct empty slots. Each non-null
 * returned string (including errors and empty strings) must be released once
 * with kotoba_string_free. Samples are 16 kHz mono, normalized float PCM. */
bool kotoba_set_ort_dylib(const char *path, char **error);
Kotoba *kotoba_load(const char *model_dir, const char *vad_path, uint32_t threads, char **error);
char *kotoba_transcribe(Kotoba *, const float *pcm, size_t count, char **error);
void kotoba_free(Kotoba *);
void kotoba_string_free(char *);

/* Optional streaming extension. If any symbol is missing, or supported()
 * returns false, use kotoba_transcribe. begin returns 0 on failure. The
 * interval is a decode target in ms [80, 2000], not a guarantee of new
 * words. An ID identifies exactly one utterance on the issuing handle.
 *
 * push accepts up to 32000 samples per call and 960000 per utterance.
 * No new partial means true and *partial == NULL. Set allow_partial=false
 * to continue encoding under load. A failed push on the current ID aborts
 * that stream. A stale ID never affects a different stream.
 *
 * Finish once with end (an owned string or NULL on error), or cancel to
 * discard all state without decoding. Never interleave batch transcription
 * on a handle with a live stream. */
bool kotoba_stream_supported(Kotoba *);
uint64_t kotoba_stream_begin(Kotoba *, uint32_t interval_ms, char **error);
bool kotoba_stream_push(Kotoba *, uint64_t id, const float *pcm, size_t count,
                        bool allow_partial, char **partial, char **error);
char *kotoba_stream_end(Kotoba *, uint64_t id, char **error);
bool kotoba_stream_cancel(Kotoba *, uint64_t id, char **error);

size_t kotoba_vad_frame_samples(void);
KotobaVad *kotoba_vad_load(const char *vad_path, char **error);
float kotoba_vad_probability(KotobaVad *, const float *pcm, size_t count, char **error);
void kotoba_vad_reset(KotobaVad *);
void kotoba_vad_free(KotobaVad *);

#ifdef __cplusplus
}
#endif
#endif
