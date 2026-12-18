#include "../openfx.hpp"
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstring>
using namespace std;
namespace {
const PropertySuite *prop;
const ParameterSuite *params;
const ImageEffectSuite *image;
OfxHost *host;
#ifdef GRAIN
constexpr K id = "org.ourvideo.film_grain", title = "OurVideo Film Grain";
constexpr double initial = .08, maximum = 1;
uint32_t hash32(uint32_t x) {
  x ^= x >> 16;
  x *= 0x7feb352d;
  x ^= x >> 15;
  x *= 0x846ca68b;
  return x ^ (x >> 16);
}
#else
constexpr K id = "org.ourvideo.chromatic_aberration",
            title = "OurVideo Chromatic Aberration";
constexpr double initial = 4, maximum = 128;
#endif
struct Frame {
  H handle{}, ptr{};
  int b[4]{}, stride{};
  ~Frame() {
    if (handle)
      image->release(handle);
  }
  bool get(H e, K name, double t) {
    H clip{};
    return !image->clip(e, name, &clip, nullptr) &&
           !image->image(clip, t, nullptr, &handle) &&
           !prop->getPtr(handle, "OfxImagePropData", 0, &ptr) && ptr &&
           !prop->getInts(handle, "OfxImagePropBounds", 4, b) &&
           !prop->getInt(handle, "OfxImagePropRowBytes", 0, &stride) &&
           b[2] > b[0] && b[3] > b[1];
  }
  float *pixel(int x, int y) {
    return reinterpret_cast<float *>(
               static_cast<char *>(ptr) +
               ptrdiff_t(clamp(y, b[1], b[3] - 1) - b[1]) * stride) +
           4 * (clamp(x, b[0], b[2] - 1) - b[0]);
  }
};
int render(H e, H args) {
  double time, amount;
  int r[4];
  H set, a;
  if (prop->getDouble(args, "OfxPropTime", 0, &time) ||
      prop->getInts(args, "OfxImageEffectPropRenderWindow", 4, r) ||
      image->parameters(e, &set) ||
      params->handle(set, "amount", &a, nullptr) ||
      params->at(a, time, &amount))
    return 1;
  Frame src, dst;
  if (!src.get(e, "Source", time) || !dst.get(e, "Output", time))
    return 1;
  for (int y = max(r[1], dst.b[1]); y < min(r[3], dst.b[3]); y++)
    for (int x = max(r[0], dst.b[0]); x < min(r[2], dst.b[2]); x++) {
      const auto s = src.pixel(x, y);
      auto d = dst.pixel(x, y);
      float alpha = d[3] = clamp(s[3], 0.f, 1.f);
#ifdef GRAIN
      auto seed = uint32_t(fmod(abs(floor(time)), 4294967296.)) ^
                  (time < 0 ? 0x80000000u : 0);
      float noise =
          float((hash32(hash32(seed) ^ hash32(x) ^ uint32_t(y) * 2654435761u) /
                     2147483648. -
                 1) *
                amount) *
          alpha;
      for (int i = 0; i < 3; i++)
        d[i] = clamp(s[i] + noise, 0.f, alpha);
#else
      double dx = x + .5 - (src.b[0] + src.b[2]) * .5,
             dy = y + .5 - (src.b[1] + src.b[3]) * .5;
      double scale = amount * 2 / max(src.b[2] - src.b[0], src.b[3] - src.b[1]);
      for (int i = 0; i < 3; i++) {
        auto q = src.pixel(x + int(round((1 - i) * dx * scale)),
                           y + int(round((1 - i) * dy * scale)));
        d[i] = clamp(q[3] > 0 ? q[i] / q[3] * alpha : s[i], 0.f, alpha);
      }
#endif
    }
  return 0;
}
int action(K name, const void *handle, H in, H) try {
  H e = const_cast<H>(handle);
  if (!strcmp(name, "OfxActionLoad")) {
    if (!host)
      return 1;
    prop = static_cast<const PropertySuite *>(
        host->fetchSuite(host->host, "OfxPropertySuite", 1));
    params = static_cast<const ParameterSuite *>(
        host->fetchSuite(host->host, "OfxParameterSuite", 1));
    image = static_cast<const ImageEffectSuite *>(
        host->fetchSuite(host->host, "OfxImageEffectSuite", 1));
    return prop && params && image ? 0 : 4;
  }
  H p;
  if (!strcmp(name, "OfxActionDescribe")) {
    if (image->properties(e, &p))
      return 1;
    prop->setStr(p, "OfxPropLabel", 0, title);
    prop->setStr(p, "OfxImageEffectPropSupportedContexts", 0, filter);
    prop->setStr(p, "OfxImageEffectPropSupportedPixelDepths", 0, depth);
    prop->setInt(p, "OfxImageEffectPropSupportsTiles", 0, 0);
    return 0;
  }
  if (!strcmp(name, "OfxImageEffectActionDescribeInContext")) {
    for (K clip : {"Source", "Output"}) {
      if (image->define(e, clip, &p))
        return 1;
      prop->setStr(p, "OfxImageEffectPropSupportedComponents", 0, rgba);
    }
    H set;
    if (image->parameters(e, &set) ||
        params->define(set, "OfxParamTypeDouble", "amount", &p))
      return 1;
    prop->setStr(p, "OfxPropLabel", 0, "Amount");
    prop->setDouble(p, "OfxParamPropDefault", 0, initial);
    prop->setDouble(p, "OfxParamPropMin", 0, 0);
    prop->setDouble(p, "OfxParamPropMax", 0, maximum);
    return 0;
  }
  if (!strcmp(name, "OfxImageEffectActionRender"))
    return render(e, in);
  return 14;
} catch (...) {
  return 1;
}
OfxPlugin plugin = {apiName, 1, id, 1, 0, [](OfxHost *h) {host=h; }, action};
} // namespace
extern "C" __declspec(dllexport) int OfxGetNumberOfPlugins() { return 1; }
extern "C" __declspec(dllexport) OfxPlugin *OfxGetPlugin(int i) {
  return i == 0 ? &plugin : nullptr;
}
