#ifndef QLANG_FFI_EXPORT_ASYNC_H
#define QLANG_FFI_EXPORT_ASYNC_H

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

QLANG_API int64_t q_add(int64_t left, int64_t right);

#ifdef __cplusplus
}
#endif

#endif /* QLANG_FFI_EXPORT_ASYNC_H */
