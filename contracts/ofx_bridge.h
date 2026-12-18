/*
 * OurVideo Clean-Room OpenFX 1.4 C++ Host Bridge ABI (v1)
 * Pure C99 / C++17 binary boundary between Rust `ourvideo-engine` and `ourvideo-ofx-cpp`.
 *
 * Conventions:
 *  - Pixel format: Premultiplied RGBA32F (4 floats per pixel, tightly packed row stride = width * 4 * sizeof(float)).
 *  - All pointers validated for NULL; all handles validated with magic numbers on the C++ side.
 *  - No C++ exceptions may cross this extern "C" boundary; every call catches (...) and returns an error code.
 */
#ifndef OURVIDEO_OFX_BRIDGE_H
#define OURVIDEO_OFX_BRIDGE_H

#include <stdint.h>
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

#if defined(_WIN32)
  #if defined(OURVIDEO_OFX_BUILD_DLL)
    #define OV_OFX_API __declspec(dllexport)
  #else
    #define OV_OFX_API
  #endif
#else
  #define OV_OFX_API __attribute__((visibility("default")))
#endif

#define OV_OFX_ABI_VERSION 1u
#define OV_OFX_MAX_PARAMS 64u
#define OV_OFX_MAX_NAME 128u

typedef enum OvOfxStatus {
    OV_OFX_OK = 0,
    OV_OFX_ERR_NULL_PTR = -1,
    OV_OFX_ERR_INVALID_HANDLE = -2,
    OV_OFX_ERR_LOAD_FAILED = -3,
    OV_OFX_ERR_SYMBOL_MISSING = -4,
    OV_OFX_ERR_PLUGIN_REJECTED = -5,
    OV_OFX_ERR_OUT_OF_BOUNDS = -6,
    OV_OFX_ERR_RENDER_FAILED = -7,
    OV_OFX_ERR_EXCEPTION = -8,
    OV_OFX_ERR_UNSUPPORTED = -9
} OvOfxStatus;

typedef enum OvOfxParamType {
    OV_OFX_PARAM_DOUBLE = 0,
    OV_OFX_PARAM_INT = 1,
    OV_OFX_PARAM_BOOL = 2,
    OV_OFX_PARAM_RGBA = 3
} OvOfxParamType;

typedef struct OvOfxParamDesc {
    char name[OV_OFX_MAX_NAME];
    char label[OV_OFX_MAX_NAME];
    OvOfxParamType param_type;
    double default_val[4];
    double min_val[4];
    double max_val[4];
} OvOfxParamDesc;

typedef struct OvOfxParamValue {
    char name[OV_OFX_MAX_NAME];
    OvOfxParamType param_type;
    double val[4];
} OvOfxParamValue;

typedef struct OvOfxPluginInfo {
    uint32_t abi_version;
    char plugin_id[OV_OFX_MAX_NAME];
    char label[OV_OFX_MAX_NAME];
    uint32_t major_version;
    uint32_t minor_version;
    uint32_t param_count;
    OvOfxParamDesc params[OV_OFX_MAX_PARAMS];
} OvOfxPluginInfo;

typedef struct OvOfxImageView {
    uint32_t width;
    uint32_t height;
    uint32_t stride_floats; /* >= width * 4 */
    float* rgba_premult;    /* length >= height * stride_floats */
} OvOfxImageView;

typedef struct OvOfxHost OvOfxHost;
typedef struct OvOfxPluginHandle OvOfxPluginHandle;

/* Host lifecycle */
OV_OFX_API OvOfxHost* ov_ofx_host_create(void);
OV_OFX_API void ov_ofx_host_destroy(OvOfxHost* host);

/* Load external .ofx / .dll OpenFX 1.4 plugin binary */
OV_OFX_API OvOfxStatus ov_ofx_load_plugin(
    OvOfxHost* host,
    const char* utf8_path,
    uint32_t plugin_index,
    OvOfxPluginHandle** out_handle,
    OvOfxPluginInfo* out_info
);

OV_OFX_API OvOfxStatus ov_ofx_unload_plugin(
    OvOfxHost* host,
    OvOfxPluginHandle* handle
);

/* Render one frame in premultiplied RGBA32F. src and dst must not alias and must have equal width/height. */
OV_OFX_API OvOfxStatus ov_ofx_render_frame(
    OvOfxHost* host,
    OvOfxPluginHandle* handle,
    double time_frame,
    const OvOfxParamValue* params,
    uint32_t param_count,
    const OvOfxImageView* src,
    OvOfxImageView* dst
);

/* Last diagnostic message for thread-local / host-scoped error reporting */
OV_OFX_API const char* ov_ofx_last_error(const OvOfxHost* host);

#ifdef __cplusplus
}
#endif

#endif /* OURVIDEO_OFX_BRIDGE_H */
