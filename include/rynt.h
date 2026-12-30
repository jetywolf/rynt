#ifndef RYNT_V1_RUNTIME_H
#define RYNT_V1_RUNTIME_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#ifndef RYNT_V1_API
#define RYNT_V1_API extern
#endif
#ifdef _WIN32
#define RYNT_V1_CALL __cdecl
#else
#define RYNT_V1_CALL
#endif

typedef struct rynt_v1_program rynt_v1_program;
typedef struct rynt_v1_instance rynt_v1_instance;
typedef struct { const uint8_t *data; size_t len; } rynt_v1_bytes;
typedef uint32_t rynt_v1_status;

#define RYNT_V1_OK          0u
#define RYNT_V1_INVALID     1u
#define RYNT_V1_UNSUPPORTED 2u
#define RYNT_V1_DENIED      3u
#define RYNT_V1_CONFLICT    4u
#define RYNT_V1_LIMIT       5u
#define RYNT_V1_INTERNAL    6u

/* Inputs are borrowed for the call. Each reply is owned by the caller,
 * including error details. Drop it with bytes_drop from the same SDK.
 * A successful handle-producing call returns an empty reply. */
RYNT_V1_API void RYNT_V1_CALL rynt_v1_bytes_drop(rynt_v1_bytes *reply);
RYNT_V1_API void RYNT_V1_CALL rynt_v1_program_drop(rynt_v1_program *program);
RYNT_V1_API void RYNT_V1_CALL rynt_v1_instance_drop(rynt_v1_instance *instance);

RYNT_V1_API rynt_v1_status RYNT_V1_CALL rynt_v1_load(
    rynt_v1_bytes packet, rynt_v1_bytes limits, rynt_v1_program **out, rynt_v1_bytes *reply);
RYNT_V1_API rynt_v1_status RYNT_V1_CALL rynt_v1_describe(
    const rynt_v1_program *program, rynt_v1_bytes *reply);
RYNT_V1_API rynt_v1_status RYNT_V1_CALL rynt_v1_start(
    const rynt_v1_program *program, rynt_v1_bytes params, rynt_v1_instance **out, rynt_v1_bytes *reply);
RYNT_V1_API rynt_v1_status RYNT_V1_CALL rynt_v1_restore(
    const rynt_v1_program *program, rynt_v1_bytes snapshot, rynt_v1_instance **out, rynt_v1_bytes *reply);
RYNT_V1_API rynt_v1_status RYNT_V1_CALL rynt_v1_feed(
    rynt_v1_instance *instance, int64_t before, rynt_v1_bytes events, rynt_v1_bytes *reply);
RYNT_V1_API rynt_v1_status RYNT_V1_CALL rynt_v1_step(
    rynt_v1_instance *instance, rynt_v1_bytes *reply);
RYNT_V1_API rynt_v1_status RYNT_V1_CALL rynt_v1_observe(
    const rynt_v1_instance *instance, rynt_v1_bytes receiver, rynt_v1_bytes *reply);
RYNT_V1_API rynt_v1_status RYNT_V1_CALL rynt_v1_snapshot(
    const rynt_v1_instance *instance, rynt_v1_bytes *reply);
RYNT_V1_API rynt_v1_status RYNT_V1_CALL rynt_v1_fork(
    const rynt_v1_instance *instance, rynt_v1_instance **out, rynt_v1_bytes *reply);

#ifdef __cplusplus
}
#endif
#endif
