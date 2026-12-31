#ifndef RYNT_V1_DEV_H
#define RYNT_V1_DEV_H

#include "rynt.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef struct rynt_v1_document rynt_v1_document;
RYNT_V1_API void RYNT_V1_CALL rynt_v1_document_drop(rynt_v1_document *document);

/* Pass a zero-length saved slice for a new document. Base is the raw
 * revision obtained from read or a successful commit on this document. */
RYNT_V1_API rynt_v1_status RYNT_V1_CALL rynt_v1_open(
    rynt_v1_bytes policy, rynt_v1_bytes limits, rynt_v1_bytes saved,
    rynt_v1_document **out, rynt_v1_bytes *reply);
RYNT_V1_API rynt_v1_status RYNT_V1_CALL rynt_v1_read(
    const rynt_v1_document *document, rynt_v1_bytes *reply);
RYNT_V1_API rynt_v1_status RYNT_V1_CALL rynt_v1_check(
    const rynt_v1_document *document, rynt_v1_bytes base, rynt_v1_bytes next, rynt_v1_bytes *reply);
RYNT_V1_API rynt_v1_status RYNT_V1_CALL rynt_v1_commit(
    rynt_v1_document *document, rynt_v1_bytes base, rynt_v1_bytes next, rynt_v1_bytes *reply);
RYNT_V1_API rynt_v1_status RYNT_V1_CALL rynt_v1_build(
    const rynt_v1_document *document, rynt_v1_bytes base, rynt_v1_bytes *reply);
RYNT_V1_API rynt_v1_status RYNT_V1_CALL rynt_v1_save(
    const rynt_v1_document *document, rynt_v1_bytes base, rynt_v1_bytes *reply);

#ifdef __cplusplus
}
#endif
#endif
