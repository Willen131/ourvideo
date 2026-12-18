#pragma once
#include <stddef.h>
// Binary layout of the OpenFX V1 suites used by the float RGBA filter host.
using H = void *;
using S = int;
using K = const char *;
struct OfxHost {
  H host;
  const void *(*fetchSuite)(H, K, int);
};
struct OfxPlugin {
  K api;
  int version;
  K id;
  unsigned major, minor;
  void (*setHost)(OfxHost *);
  S (*mainEntry)(K, const void *, H, H);
};
struct PropertySuite {
  S (*setPtr)(H, K, int, H);
  S (*setStr)(H, K, int, K);
  S (*setDouble)(H, K, int, double);
  S (*setInt)(H, K, int, int);
  S (*setPtrs)(H, K, int, const H *);
  S (*setStrs)(H, K, int, const K *);
  S (*setDoubles)(H, K, int, const double *);
  S (*setInts)(H, K, int, const int *);
  S (*getPtr)(H, K, int, H *);
  S (*getStr)(H, K, int, char **);
  S (*getDouble)(H, K, int, double *);
  S (*getInt)(H, K, int, int *);
  S (*getPtrs)(H, K, int, H *);
  S (*getStrs)(H, K, int, char **);
  S (*getDoubles)(H, K, int, double *);
  S (*getInts)(H, K, int, int *);
  S (*reset)(H, K);
  S (*dimension)(H, K, int *);
};
struct ParameterSuite {
  S (*define)(H, K, K, H *);
  S (*handle)(H, K, H *, H *);
  S (*properties)(H, H *);
  S (*paramProperties)(H, H *);
  S (*get)(H, ...);
  S (*at)(H, double, ...);
  S (*derivative)(H, double, ...);
  S (*integral)(H, double, double, ...);
  S (*set)(H, ...);
  S (*setAt)(H, double, ...);
  S (*keys)(H, unsigned *);
  S (*keyTime)(H, unsigned, double *);
  S (*keyIndex)(H, double, int, int *);
  S (*remove)(H, double);
  S (*clear)(H);
  S (*copy)(H, H, double, const double *);
  S (*edit)(H, K);
  S (*end)(H);
};
struct ImageEffectSuite {
  S (*properties)(H, H *);
  S (*parameters)(H, H *);
  S (*define)(H, K, H *);
  S (*clip)(H, K, H *, H *);
  S (*clipProps)(H, H *);
  S (*image)(H, double, const double *, H *);
  S (*release)(H);
  S (*region)(H, double, double *);
  S (*abort)(H);
  S (*alloc)(H, size_t, H *);
  S (*freeMemory)(H);
  S (*lock)(H, H *);
  S (*unlock)(H);
};
constexpr K filter = "OfxImageEffectContextFilter",
            rgba = "OfxImageComponentRGBA", apiName = "OfxImageEffectPluginAPI",
            depth = "OfxBitDepthFloat";
