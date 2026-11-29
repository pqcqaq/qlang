#ifndef QLANG_EXTERN_C_SURFACE_FFI_H
#define QLANG_EXTERN_C_SURFACE_FFI_H

#include <stdbool.h>
#include <stdint.h>

#ifndef QLANG_API
#if defined(_WIN32)
#  if defined(QLANG_STATIC)
#    define QLANG_API
#  elif defined(QLANG_BUILDING)
#    define QLANG_API __declspec(dllexport)
#  else
#    define QLANG_API __declspec(dllimport)
#  endif
#else
#  define QLANG_API
#endif
#endif /* QLANG_API */

#ifdef __cplusplus
extern "C" {
#endif

void q_host_log(const uint8_t* message);
int64_t q_host_add(int64_t left, int64_t right);
QLANG_API int64_t q_exported(int64_t value);

#ifdef __cplusplus
}
#endif

#endif /* QLANG_EXTERN_C_SURFACE_FFI_H */
