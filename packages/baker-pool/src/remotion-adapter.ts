import React, { createElement as h, createRef } from "react";
import { createRoot } from "react-dom/client";
import { flushSync } from "react-dom";
import { Player, type PlayerRef } from "@remotion/player";
import { useCurrentFrame, delayRender, continueRender } from "remotion";
import { markup, type Request } from "./registry.ts";

export function mountRemotion(
  req: Request,
  custom?: React.ComponentType<Record<string, unknown>>,
) {
  const ref = createRef<PlayerRef>();
  const root = createRoot(document.body);
  let rendered = -1;
  const total = req.durationFrames + req.handleBefore + req.handleAfter;
  function Block() {
    const frame = useCurrentFrame();
    React.useLayoutEffect(() => {
      rendered = frame;
    }, [frame]);
    return custom
      ? h(custom, req.props)
      : h("div", {
          style: { width: "100%", height: "100%" },
          dangerouslySetInnerHTML: {
            __html: markup(req, frame - req.handleBefore),
          },
        });
  }
  const token = delayRender("Prepare fonts");
  flushSync(() =>
    root.render(
      h(Player, {
        ref,
        component: Block,
        inputProps: {},
        compositionWidth: req.width,
        compositionHeight: req.height,
        fps: req.fpsNum / req.fpsDen,
        durationInFrames: total,
        numberOfSharedAudioTags: 0,
        controls: false,
        style: { width: "100%", height: "100%" },
      }),
    ),
  );
  document.fonts.ready.then(() => continueRender(token));
  return async (frame: number) => {
    const target = frame + req.handleBefore;
    flushSync(() => ref.current!.seekTo(target));
    const scope = window as typeof window & {
      remotion_delayRenderHandles: number[];
      remotion_cancelledError?: string;
    };
    for (let i = 0; i < 1200; i++) {
      if (scope.remotion_cancelledError)
        throw Error(scope.remotion_cancelledError);
      if (rendered === target && !scope.remotion_delayRenderHandles.length)
        return;
      await new Promise((r) => setTimeout(r, 12));
    }
    throw Error("Remotion frame timed out: " + target);
  };
}
