import { markup, type Request } from "./registry.ts";

// HyperFrames compositions can expose a seek function or register paused
// timelines. The public clock is in frames; GSAP receives seconds.
export function mountHyperframes(req: Request, source?: string) {
  const scope = window as typeof window & {
    __ourvideoSeek?: (frame: number) => unknown;
    __timelines?: Record<string, { seek: (time: number) => void }>;
  };
  if (source) {
    document.open();
    document.write(source);
    document.close();
  }
  const seek = scope.__ourvideoSeek;
  return async (frame: number) => {
    if (!source) document.body.innerHTML = markup(req, frame);
    else if (seek) await seek(frame);
    else {
      const time = (frame * req.fpsDen) / req.fpsNum;
      for (const tl of Object.values(scope.__timelines ?? {})) tl.seek(time);
      for (const anim of document.getAnimations()) {
        anim.pause();
        anim.currentTime = time * 1000;
      }
    }
  };
}
