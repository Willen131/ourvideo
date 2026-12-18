import type { Request } from "./registry.ts";
export function compileBadge(r: Request) {
  const unit = Math.min(r.width / 1280, r.height / 720);
  const k = (v: unknown) => ({ a: 0, k: v });
  const linear = (s: number[], end: number[]) =>
    r.durationFrames === 1
      ? k(s)
      : {
          a: 1,
          k: [
            {
              t: 0,
              s,
              o: { x: [0.33], y: [0.33] },
              i: { x: [0.67], y: [0.67] },
            },
            { t: r.durationFrames - 1, s: end },
          ],
        };
  const rgb = (hex: string) =>
    [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
  const accent = String(r.props.accent);
  const zero = Array.from({ length: 4 }, () => [0, 0]);
  const shapes = [
    {
      ty: "sh",
      ks: k({
        v: [
          [-106, 0],
          [0, -38],
          [106, 0],
          [0, 38],
        ],
        c: true,
        i: zero,
        o: zero,
      }),
    },
    { ty: "el", p: k([0, 0]), s: k([330, 330]) },
  ];
  return {
    v: "5.12.2",
    nm: "Vector badge",
    w: r.width,
    h: r.height,
    fr: r.fpsNum / r.fpsDen,
    ip: 0,
    op: r.durationFrames,
    assets: [],
    layers: shapes.map((geometry, i) => ({
      ty: 4,
      ind: i + 1,
      nm: i ? "Disc" : "Needle",
      ip: 0,
      op: r.durationFrames,
      st: 0,
      sr: 1,
      bm: 0,
      ks: {
        p: k([r.width / 2, r.height / 2]),
        a: k([0, 0]),
        s: linear([unit * 60, unit * 60], [unit * 100, unit * 100]),
        r: i ? k(0) : linear([0], [90]),
        o: k(100),
      },
      shapes: [
        geometry,
        {
          ty: "fl",
          r: 1,
          c: k(
            rgb(
              i
                ? /^#[0-9a-f]{6}$/i.test(accent)
                  ? accent
                  : "#D3FA63"
                : "#151B20",
            ),
          ),
          o: k(100),
        },
      ],
    })),
  };
}
