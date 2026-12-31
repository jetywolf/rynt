#ifndef RYNT_V1_DIAGNOSTICS_H
#define RYNT_V1_DIAGNOSTICS_H

#include "rynt_dev.h"

#ifdef __cplusplus
extern "C" {
#endif

/* Optional trusted editor calls. The caller controls the document and scope.
 * required is a record {eventName: ruleId}. Returns a Report. */
RYNT_V1_API rynt_v1_status RYNT_V1_CALL rynt_v1_check_coverage(
    const rynt_v1_document *document, rynt_v1_bytes base, rynt_v1_bytes receiver,
    rynt_v1_bytes required, rynt_v1_bytes *reply);

/* Authorize and replay one batch on a private fork. scope is a list of IDs,
 * limits is {bytes: i64, facts: i64}. Returns a Trace or protocol null.
 * See diagnostics.d.ts for the exact result schema. */
RYNT_V1_API rynt_v1_status RYNT_V1_CALL rynt_v1_replay(
    const rynt_v1_document *document, rynt_v1_bytes base, const rynt_v1_instance *before,
    rynt_v1_bytes scope, rynt_v1_bytes limits, rynt_v1_bytes *reply);

#ifdef __cplusplus
}
#endif
#endif
