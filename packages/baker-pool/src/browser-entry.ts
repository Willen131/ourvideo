import { mountRemotion } from "./remotion-adapter.ts";
import { mountHyperframes } from "./hyperframes-adapter.ts";
import type { Request } from "./registry.ts";
import type { ComponentType } from "react";

export function boot(
  req: Request,
  source?: string,
  component?: ComponentType<Record<string, unknown>>,
) {
  document.documentElement.style.cssText =
    "background:transparent;width:100%;height:100%;overflow:hidden";
  document.body.style.cssText =
    "margin:0;width:100%;height:100%;background:transparent";
  Object.assign(window, { __ourvideoProps: req.props });
  const seek =
    req.engine === "remotion"
      ? mountRemotion(req, component)
      : mountHyperframes(req, source);
  Object.assign(window, {
    __ourvideoSeek: async (frame: number) => {
      await seek(frame);
      await document.fonts.ready;
      await Promise.all(Array.from(document.images, (i) => i.decode()));
      await new Promise((r) =>
        requestAnimationFrame(() => requestAnimationFrame(r)),
      );
    },
  });
}
