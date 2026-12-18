#define NOMINMAX
#define WIN32_LEAN_AND_MEAN
#include "../../contracts/ofx_bridge.h"
#include "openfx.hpp"
#include <algorithm>
#include <cmath>
#include <cstdarg>
#include <cstdio>
#include <cstring>
#include <map>
#include <memory>
#include <mutex>
#include <string>
#include <variant>
#include <vector>
#include <windows.h>

namespace {
using namespace std;
using Value = variant<int, double, void *, string>;
struct Props {
  map<string, vector<Value>> data;
  template <class T> T read(K key, int i, T fallback) {
    auto it = data.find(key);
    if (it != data.end() && i >= 0 && size_t(i) < it->second.size())
      if (auto p = get_if<T>(&it->second[i]))
        return *p;
    return fallback;
  }
};
constexpr S kOfxStatErrMemory = 8;
// Internal writes must propagate allocation failures to the enclosing
// bridge entry point rather than leave a partially initialized image.
template <class T> S writeProperty(H h, K key, int i, T x) {
  if (!h || !key || i < 0 || i > 4096)
    return 10;
  auto &list = static_cast<Props *>(h)->data[key];
  if (list.size() <= size_t(i))
    list.resize(i + 1);
  if constexpr (is_same_v<T, K>)
    list[i] = string(x ? x : "");
  else
    list[i] = x;
  return 0;
}
template <class T> S put(H h, K key, int i, T x) noexcept try {
  return writeProperty(h, key, i, x);
} catch (...) {
  return kOfxStatErrMemory;
}
template <class T> S take(H h, K key, int i, T *out) noexcept try {
  if (!h || !key || !out || i < 0)
    return 9;
  auto &m = static_cast<Props *>(h)->data;
  auto it = m.find(key);
  if (it == m.end() || size_t(i) >= it->second.size())
    return 10;
  auto &v = it->second[i];
  if constexpr (is_same_v<T, char *>) {
    if (auto p = get_if<string>(&v)) {
      *out = p->data();
      return 0;
    }
  } else if (auto p = get_if<T>(&v)) {
    *out = *p;
    return 0;
  }
  return 11;
} catch (...) {
  return kOfxStatErrMemory;
}
template <class T> S writeProperties(H h, K k, int n, const T *x) {
  if (!x || n < 0 || n > 4096)
    return 10;
  for (int i = 0; i < n; i++)
    if (int r = writeProperty(h, k, i, x[i]))
      return r;
  return 0;
}
template <class T> S setMany(H h, K k, int n, const T *x) noexcept try {
  return writeProperties(h, k, n, x);
} catch (...) {
  return kOfxStatErrMemory;
}
template <class T> S getMany(H h, K k, int n, T *x) noexcept try {
  if (!x || n < 0 || n > 4096)
    return 10;
  for (int i = 0; i < n; i++)
    if (int r = take(h, k, i, x + i))
      return r;
  return 0;
} catch (...) {
  return kOfxStatErrMemory;
}
PropertySuite props = {put,
                       put,
                       put,
                       put,
                       setMany,
                       setMany,
                       setMany,
                       setMany,
                       take,
                       take,
                       take,
                       take,
                       getMany,
                       getMany,
                       getMany,
                       getMany,
                       [](H h, K k) noexcept {
                         try {
                           if (!h || !k)
                             return 9;
                           static_cast<Props *>(h)->data.erase(k);
                           return 0;
                         } catch (...) {
                           return kOfxStatErrMemory;
                         }
                       },
                       [](H h, K k, int *n) noexcept {
                         try {
                           if (!h || !k || !n)
                             return 9;
                           auto &m = static_cast<Props *>(h)->data;
                           if (!m.count(k))
                             return 3;
                           *n = int(m.at(k).size());
                           return 0;
                         } catch (...) {
                           return kOfxStatErrMemory;
                         }
                       }};
struct Param : Props {
  OvOfxParamType type{};
  double val[4]{};
};
struct Clip : Props {
  Props image;
};
struct Effect : Props {
  map<string, Param> params;
  map<string, Clip> clips;
};
template <class T> S properties(H h, H *p) noexcept try {
  if (!h || !p)
    return 9;
  *p = static_cast<Props *>(static_cast<T *>(h));
  return 0;
} catch (...) {
  return kOfxStatErrMemory;
}
template <class T>
S lookup(map<string, T> &m, K name, H *handle, H *p) noexcept try {
  if (!name || !handle || !m.count(name))
    return 9;
  *handle = &m.at(name);
  return p ? properties<T>(*handle, p) : 0;
} catch (...) {
  return kOfxStatErrMemory;
}
S defineParam(H h, K type, K name, H *p) noexcept try {
  if (!h || !type || !name || strlen(name) >= 128)
    return 9;
  auto &m = static_cast<Effect *>(h)->params;
  if (m.size() >= 64 || m.count(name))
    return 6;
  string t = type;
  OvOfxParamType kind;
  if (t == "OfxParamTypeDouble")
    kind = OV_OFX_PARAM_DOUBLE;
  else if (t == "OfxParamTypeInteger")
    kind = OV_OFX_PARAM_INT;
  else if (t == "OfxParamTypeBoolean")
    kind = OV_OFX_PARAM_BOOL;
  else if (t == "OfxParamTypeRGBA")
    kind = OV_OFX_PARAM_RGBA;
  else
    return 5;
  auto &param = m[name];
  param.type = kind;
  if (auto status = put(static_cast<Props *>(&param), "OfxPropName", 0, name)) {
    m.erase(name);
    return status;
  }
  return p ? properties<Param>(&param, p) : 0;
} catch (...) {
  return kOfxStatErrMemory;
}
S value(H h, va_list args) noexcept try {
  if (!h)
    return 9;
  auto &a = *static_cast<Param *>(h);
  if (a.type == OV_OFX_PARAM_INT || a.type == OV_OFX_PARAM_BOOL) {
    auto p = va_arg(args, int *);
    if (!p)
      return 9;
    *p = int(a.val[0]);
  } else
    for (int i = 0; i < (a.type == OV_OFX_PARAM_RGBA ? 4 : 1); i++) {
      auto p = va_arg(args, double *);
      if (!p)
        return 9;
      *p = a.val[i];
    }
  return 0;
} catch (...) {
  return kOfxStatErrMemory;
}
S current(H h, ...) noexcept try {
  va_list a;
  va_start(a, h);
  int r = value(h, a);
  va_end(a);
  return r;
} catch (...) {
  return kOfxStatErrMemory;
}
S timed(H h, double t, ...) noexcept try {
  va_list a;
  va_start(a, t);
  int r = value(h, a);
  va_end(a);
  return r;
} catch (...) {
  return kOfxStatErrMemory;
}
template <class... A> S unsupported(A...) noexcept try {
  return 5;
} catch (...) {
  return kOfxStatErrMemory;
}
S unsupportedTime(H, double, ...) noexcept try { return 5; } catch (...) {
  return kOfxStatErrMemory;
}
S unsupportedRange(H, double, double, ...) noexcept try {
  return 5;
} catch (...) {
  return kOfxStatErrMemory;
}
S unsupportedSet(H, ...) noexcept try { return 5; } catch (...) {
  return kOfxStatErrMemory;
}
ParameterSuite parameters = {
    defineParam,
    [](H h, K n, H *a, H *b) noexcept {
      try {
        return h ? lookup(static_cast<Effect *>(h)->params, n, a, b) : 9;
      } catch (...) {
        return kOfxStatErrMemory;
      }
    },
    properties<Effect>,
    properties<Param>,
    current,
    timed,
    unsupportedTime,
    unsupportedRange,
    unsupportedSet,
    unsupportedTime,
    [](H h, unsigned *n) noexcept {
      try {
        if (!h || !n)
          return 9;
        *n = 0;
        return 0;
      } catch (...) {
        return kOfxStatErrMemory;
      }
    },
    unsupported,
    unsupported,
    unsupported,
    unsupported,
    unsupported,
    unsupported,
    unsupported};
ImageEffectSuite images = {
    properties<Effect>,
    [](H h, H *p) noexcept {
      try {
        if (!h || !p)
          return 9;
        *p = h;
        return 0;
      } catch (...) {
        return kOfxStatErrMemory;
      }
    },
    [](H h, K n, H *p) noexcept {
      try {
        if (!h || !n)
          return 9;
        auto &clip = static_cast<Effect *>(h)->clips[n];
        return p ? properties<Clip>(&clip, p) : 0;
      } catch (...) {
        return kOfxStatErrMemory;
      }
    },
    [](H h, K n, H *a, H *b) noexcept {
      try {
        return h ? lookup(static_cast<Effect *>(h)->clips, n, a, b) : 9;
      } catch (...) {
        return kOfxStatErrMemory;
      }
    },
    properties<Clip>,
    [](H h, double, const double *, H *p) noexcept {
      try {
        if (!h || !p)
          return 9;
        auto &im = static_cast<Clip *>(h)->image;
        if (!im.read<H>("OfxImagePropData", 0, nullptr))
          return 1;
        *p = &im;
        return 0;
      } catch (...) {
        return kOfxStatErrMemory;
      }
    },
    [](H p) noexcept {
      try {
        return p ? 0 : 9;
      } catch (...) {
        return kOfxStatErrMemory;
      }
    },
    [](H h, double, double *r) noexcept {
      try {
        if (!h || !r)
          return 9;
        int rect[4];
        if (auto status = getMany(&static_cast<Clip *>(h)->image,
                                  "OfxImagePropBounds", 4, rect))
          return status;
        copy_n(rect, 4, r);
        return 0;
      } catch (...) {
        return kOfxStatErrMemory;
      }
    },
    [](H) noexcept {
      try {
        return 0;
      } catch (...) {
        return kOfxStatErrMemory;
      }
    },
    [](H, size_t n, H *p) noexcept {
      try {
        if (!p)
          return 9;
        *p = malloc(n);
        return *p ? 0 : 8;
      } catch (...) {
        return kOfxStatErrMemory;
      }
    },
    [](H p) noexcept {
      try {
        free(p);
        return 0;
      } catch (...) {
        return kOfxStatErrMemory;
      }
    },
    [](H h, H *p) noexcept {
      try {
        if (!h || !p)
          return 9;
        *p = h;
        return 0;
      } catch (...) {
        return kOfxStatErrMemory;
      }
    },
    [](H p) noexcept {
      try {
        return p ? 0 : 9;
      } catch (...) {
        return kOfxStatErrMemory;
      }
    }};
const void *fetch(H, K name, int version) noexcept try {
  if (!name || version != 1)
    return nullptr;
  if (!strcmp(name, "OfxPropertySuite"))
    return &props;
  if (!strcmp(name, "OfxParameterSuite"))
    return &parameters;
  if (!strcmp(name, "OfxImageEffectSuite"))
    return &images;
  return nullptr;
} catch (...) {
  return nullptr;
}
thread_local char diagnostic[512]{};
OvOfxStatus fail(OvOfxStatus code, K msg) noexcept {
  snprintf(diagnostic, sizeof diagnostic, "%s", msg);
  return code;
}
constexpr unsigned hostMagic = 0x4f564831, pluginMagic = 0x4f565031;
mutex gate;
template <size_t N> void label(char (&dst)[N], K s) {
  snprintf(dst, N, "%s", s);
}
} // namespace
struct OvOfxPluginHandle {
  unsigned magic = pluginMagic;
  HMODULE dll{};
  OfxPlugin *plugin{};
  Effect effect;
  bool loaded = false, created = false;
  int call(K name, H in = nullptr) {
    return plugin->mainEntry(name, &effect, in, nullptr);
  }
  ~OvOfxPluginHandle() {
    try {
      if (created)
        call("OfxActionDestroyInstance");
    } catch (...) {
    }
    try {
      if (loaded)
        plugin->mainEntry("OfxActionUnload", nullptr, nullptr, nullptr);
    } catch (...) {
    }
    if (dll)
      FreeLibrary(dll);
    magic = 0;
  }
};
struct OvOfxHost {
  unsigned magic = hostMagic;
  Props info;
  OfxHost api{&info, fetch};
  map<OvOfxPluginHandle *, unique_ptr<OvOfxPluginHandle>> plugins;
  OvOfxHost() {
    writeProperty(&info, "OfxPropName", 0, "OurVideo");
    writeProperty(&info, "OfxPropLabel", 0, "OurVideo");
    writeProperty(&info, "OfxPropAPIVersion", 0, 1);
    writeProperty(&info, "OfxPropAPIVersion", 1, 4);
    writeProperty(&info, "OfxImageEffectPropSupportedContexts", 0, filter);
    writeProperty(&info, "OfxImageEffectPropSupportedComponents", 0, rgba);
    writeProperty(&info, "OfxImageEffectPropSupportedPixelDepths", 0, depth);
  }
};
namespace {
map<OvOfxHost *, unique_ptr<OvOfxHost>> hosts;
bool valid(OvOfxHost *h) { return hosts.count(h) && h->magic == hostMagic; }
bool valid(OvOfxHost *h, OvOfxPluginHandle *p) {
  return valid(h) && h->plugins.count(p) && p->magic == pluginMagic;
}
double number(Param &a, K key, int i, double def) {
  return a.read(key, i,
                a.read(key, i,
                       def == 0  ? 0
                       : def < 0 ? INT_MIN
                                 : INT_MAX) *
                    1.0);
}
void bindImage(Clip &c, const OvOfxImageView &v) {
  int bounds[] = {0, 0, int(v.width), int(v.height)};
  for (Props *p : {static_cast<Props *>(&c), &c.image}) {
    writeProperty(p, "OfxImageEffectPropComponents", 0, rgba);
    writeProperty(p, "OfxImageEffectPropPixelDepth", 0, depth);
    writeProperty(p, "OfxImageEffectPropPreMultiplication", 0,
                  "OfxImageAlphaPremultiplied");
    writeProperty(p, "OfxImagePropPixelAspectRatio", 0, 1.);
  }
  writeProperty(&c.image, "OfxImagePropData", 0,
                static_cast<H>(v.rgba_premult));
  writeProperty(&c.image, "OfxImagePropRowBytes", 0, int(v.stride_floats * 4));
  writeProperties(&c.image, "OfxImagePropBounds", 4, bounds);
  writeProperties(&c.image, "OfxImagePropRegionOfDefinition", 4, bounds);
}
// Inspect the descriptor without calling setHost or issuing any OFX actions.
OvOfxStatus openDescriptor(K path, uint32_t index, OvOfxPluginHandle &p) {
  int n =
      MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1, nullptr, 0);
  vector<wchar_t> file(n);
  if (!n || !MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1,
                                 file.data(), n))
    return fail(OV_OFX_ERR_LOAD_FAILED, "Invalid UTF-8 path");
  if (!(p.dll = LoadLibraryW(file.data())))
    return fail(OV_OFX_ERR_LOAD_FAILED, "LoadLibraryW failed");
  auto count = reinterpret_cast<int (*)()>(
      GetProcAddress(p.dll, "OfxGetNumberOfPlugins"));
  auto getPlugin = reinterpret_cast<OfxPlugin *(*)(int)>(
      GetProcAddress(p.dll, "OfxGetPlugin"));
  if (!count || !getPlugin)
    return fail(OV_OFX_ERR_SYMBOL_MISSING, "Missing OFX entry points");
  int total = count();
  if (total <= 0 || index >= unsigned(total))
    return fail(OV_OFX_ERR_OUT_OF_BOUNDS, "Plugin index");
  auto q = p.plugin = getPlugin(int(index));
  if (!q || !q->api || strcmp(q->api, apiName) || q->version != 1 || !q->id ||
      strlen(q->id) >= 128 || !q->setHost || !q->mainEntry)
    return fail(OV_OFX_ERR_PLUGIN_REJECTED, "Invalid image effect");
  return OV_OFX_OK;
}
} // namespace
#define FIREWALL                                                               \
  catch (...) {                                                                \
    return fail(OV_OFX_ERR_EXCEPTION, "OpenFX exception");                     \
  }
extern "C" {
OvOfxHost *ov_ofx_host_create() try {
  lock_guard lock(gate);
  auto h = make_unique<OvOfxHost>();
  auto key = h.get();
  hosts.emplace(key, move(h));
  return key;
} catch (...) {
  fail(OV_OFX_ERR_EXCEPTION, "Host creation failed");
  return nullptr;
}
void ov_ofx_host_destroy(OvOfxHost *h) try {
  lock_guard lock(gate);
  if (valid(h)) {
    h->magic = 0;
    hosts.erase(h);
  }
} catch (...) {
  fail(OV_OFX_ERR_EXCEPTION, "Host destruction failed");
}
const char *ov_ofx_last_error(const OvOfxHost *h) try {
  lock_guard lock(gate);
  return !h || valid(const_cast<OvOfxHost *>(h)) ? diagnostic : "Invalid host";
} catch (...) {
  return "OpenFX diagnostic failed";
}
OvOfxStatus ov_ofx_unload_plugin(OvOfxHost *h, OvOfxPluginHandle *p) try {
  lock_guard lock(gate);
  if (!h || !p)
    return fail(OV_OFX_ERR_NULL_PTR, "Null handle");
  if (!valid(h, p))
    return fail(OV_OFX_ERR_INVALID_HANDLE, "Invalid handle");
  h->plugins.erase(p);
  return OV_OFX_OK;
}
FIREWALL
// Optional bridge extension for identifying replacements before ActionLoad.
OV_OFX_API OvOfxStatus ov_ofx_probe_plugin(K path, uint32_t index,
                                           OvOfxPluginInfo *info) try {
  lock_guard lock(gate);
  if (!path || !info)
    return fail(OV_OFX_ERR_NULL_PTR, "Missing probe argument");
  OvOfxPluginHandle probe;
  if (auto status = openDescriptor(path, index, probe))
    return status;
  *info = {};
  info->abi_version = OV_OFX_ABI_VERSION;
  label(info->plugin_id, probe.plugin->id);
  return OV_OFX_OK;
}
FIREWALL
OvOfxStatus ov_ofx_load_plugin(OvOfxHost *h, K path, uint32_t index,
                               OvOfxPluginHandle **out,
                               OvOfxPluginInfo *info) try {
  lock_guard lock(gate);
  if (out)
    *out = nullptr;
  if (!h || !path || !out || !info)
    return fail(OV_OFX_ERR_NULL_PTR, "Missing load argument");
  if (!valid(h))
    return fail(OV_OFX_ERR_INVALID_HANDLE, "Invalid host");
  auto p = make_unique<OvOfxPluginHandle>();
  if (auto status = openDescriptor(path, index, *p))
    return status;
  auto q = p->plugin;
  // A second ActionLoad would share DLL state with the still-live instance.
  for (const auto &entry : h->plugins)
    if (!strcmp(entry.second->plugin->id, q->id))
      return fail(OV_OFX_ERR_PLUGIN_REJECTED, "Plugin already loaded");
  q->setHost(&h->api);
  int r = q->mainEntry("OfxActionLoad", nullptr, nullptr, nullptr);
  if (r && r != 14)
    return fail(OV_OFX_ERR_PLUGIN_REJECTED, "ActionLoad failed");
  p->loaded = true;
  Props context;
  writeProperty(&context, "OfxImageEffectPropContext", 0, filter);
  writeProperty(static_cast<Props *>(&p->effect), "OfxImageEffectPropContext",
                0, filter);
  if (p->call("OfxActionDescribe") ||
      p->call("OfxImageEffectActionDescribeInContext", &context) ||
      !p->effect.clips.count("Source") || !p->effect.clips.count("Output"))
    return fail(OV_OFX_ERR_PLUGIN_REJECTED, "Requires float RGBA filter");
  *info = {};
  info->abi_version = OV_OFX_ABI_VERSION;
  label(info->plugin_id, q->id);
  label(info->label, p->effect.read<string>("OfxPropLabel", 0, q->id).c_str());
  info->major_version = q->major;
  info->minor_version = q->minor;
  for (auto &[name, a] : p->effect.params) {
    auto &d = info->params[info->param_count++];
    label(d.name, name.c_str());
    label(d.label, a.read<string>("OfxPropLabel", 0, name).c_str());
    d.param_type = a.type;
    for (int i = 0; i < 4; i++) {
      a.val[i] = d.default_val[i] = number(a, "OfxParamPropDefault", i, 0);
      d.min_val[i] = number(a, "OfxParamPropMin", i, -1);
      d.max_val[i] = number(a, "OfxParamPropMax", i, 1);
    }
  }
  r = p->call("OfxActionCreateInstance");
  if (r && r != 14)
    return fail(OV_OFX_ERR_PLUGIN_REJECTED, "Instance rejected");
  p->created = true;
  auto key = p.get();
  h->plugins.emplace(key, move(p));
  *out = key;
  return OV_OFX_OK;
}
FIREWALL
OvOfxStatus ov_ofx_render_frame(OvOfxHost *h, OvOfxPluginHandle *p, double time,
                                const OvOfxParamValue *values, uint32_t count,
                                const OvOfxImageView *src,
                                OvOfxImageView *dst) try {
  lock_guard lock(gate);
  if (!h || !p || !src || !dst || !src->rgba_premult || !dst->rgba_premult ||
      (count && !values))
    return fail(OV_OFX_ERR_NULL_PTR, "Missing render argument");
  if (!valid(h, p))
    return fail(OV_OFX_ERR_INVALID_HANDLE, "Invalid plugin handle");
  auto invalid = [](const OvOfxImageView &v) {
    return !v.width || !v.height || v.width > 32768 || v.height > 32768 ||
           v.stride_floats < v.width * 4 || v.stride_floats > INT_MAX / 4 ||
           uint64_t(v.height) * v.stride_floats > INT_MAX;
  };
  uintptr_t s = uintptr_t(src->rgba_premult), d = uintptr_t(dst->rgba_premult);
  if (count > 64 || !isfinite(time) || invalid(*src) || invalid(*dst) ||
      src->width != dst->width || src->height != dst->height ||
      (s <= d ? d - s < size_t(src->height) * src->stride_floats * 4
              : s - d < size_t(dst->height) * dst->stride_floats * 4))
    return fail(OV_OFX_ERR_OUT_OF_BOUNDS, "Image bounds, aliasing or count");
  auto &m = p->effect.params;
  for (auto &item : m)
    for (int i = 0; i < 4; i++)
      item.second.val[i] = number(item.second, "OfxParamPropDefault", i, 0);
  for (unsigned j = 0; j < count; j++) {
    auto &v = values[j];
    if (!memchr(v.name, 0, sizeof v.name) || !m.count(v.name) ||
        m.at(v.name).type != v.param_type)
      return fail(OV_OFX_ERR_UNSUPPORTED, "Unknown parameter or type");
    auto &a = m.at(v.name);
    for (int i = 0; i < (a.type == OV_OFX_PARAM_RGBA ? 4 : 1); i++) {
      if (!isfinite(v.val[i]))
        return fail(OV_OFX_ERR_OUT_OF_BOUNDS, "Non-finite parameter");
      a.val[i] = max(number(a, "OfxParamPropMin", i, -1),
                     min(number(a, "OfxParamPropMax", i, 1), v.val[i]));
    }
  }
  auto &from = p->effect.clips.at("Source");
  auto &to = p->effect.clips.at("Output");
  struct Cleanup {
    Clip &a, &b;
    ~Cleanup() {
      a.image.data.clear();
      b.image.data.clear();
    }
  } cleanup{from, to};
  bindImage(from, *src);
  bindImage(to, *dst);
  Props args;
  int rect[] = {0, 0, int(src->width), int(src->height)};
  double scale[] = {1., 1.};
  writeProperty(&args, "OfxPropTime", 0, time);
  writeProperties(&args, "OfxImageEffectPropRenderWindow", 4, rect);
  writeProperties(&args, "OfxImageEffectPropRenderScale", 2, scale);
  writeProperty(&args, "OfxImageEffectPropFieldToRender", 0, "OfxFieldNone");
  if (p->call("OfxImageEffectActionRender", &args))
    return fail(OV_OFX_ERR_RENDER_FAILED, "Render failed");
  return OV_OFX_OK;
}
FIREWALL
}
