export type Engine = "remotion" | "hyperframes";
export type Props = Record<string, unknown>;
export type Request = {
  engine: Engine;
  templateId: string;
  props: Props;
  sourcePath?: string | null;
  width: number;
  height: number;
  fpsNum: number;
  fpsDen: number;
  durationFrames: number;
  handleBefore: number;
  handleAfter: number;
  qualityTier: "proxy" | "master";
  contentHash?: string;
  rawRgba?: boolean;
};
const catalog = [
  [
    "kinetic-type",
    "Kinetic typography",
    { title: "AFTER HOURS", label: "01   /   FIELD NOTES" },
  ],
  [
    "lower-third",
    "Editorial lower third",
    { title: "Lena Lin", label: "Director of photography" },
  ],
  [
    "metric-counter",
    "Metric counter",
    { label: "AUDIENCE RETENTION", value: 86.4, suffix: "%" },
  ],
  [
    "signal-chart",
    "Animated bars and line",
    { label: "WEEKLY REACH", values: [23, 46, 33, 71, 57, 92, 84] },
  ],
  [
    "code-card",
    "Code showcase",
    {
      label: "sequence.ts",
      code: "const scene = timeline.at(24)\nscene.opacity.easeTo(1)\nreturn scene.render()",
    },
  ],
  ["split-curtain", "Split curtain", { label: "02   /   INTERLUDE" }],
  [
    "camera-card",
    "Perspective study",
    { label: "SERIES   /   07", title: "Parallax" },
  ],
  ["vector-badge", "Vector badge", { accent: "#FF7043" }],
] as const;
export const registry = (["remotion", "hyperframes"] as const).flatMap(
  (engine) =>
    catalog.map(([templateId, name, defaults]) => {
      const defaultProps: Props = { accent: "#D3FA63", ...defaults };
      const schema = {
        type: "object",
        properties: Object.fromEntries(
          Object.entries(defaultProps).map(([k, v]) => [
            k,
            Array.isArray(v)
              ? { type: "array", items: { type: "number" } }
              : { type: typeof v },
          ]),
        ),
      };
      return {
        engine,
        templateId,
        name,
        defaultProps,
        schema,
        vectorFallbackLottie: templateId === "vector-badge",
      };
    }),
);
export function progress(frame: number, duration: number) {
  return Math.max(0, Math.min(1, frame / Math.max(1, duration - 1)));
}
export function markup(req: Request, frame: number) {
  const p = req.props;
  const escape = (s: unknown) =>
    String(s ?? "")
      .replaceAll("&", "&amp;")
      .replaceAll("<", "&lt;")
      .replaceAll(">", "&gt;");
  const title = escape(p.title),
    label = escape(p.label);
  const a = /^#[0-9a-f]{6}$/i.test(String(p.accent))
    ? String(p.accent)
    : "#D3FA63";
  const ink = "#151B20",
    paper = "#F6F3E9";
  const t = progress(frame, req.durationFrames),
    ease = (x: number) => 1 - (1 - Math.min(1, Math.max(0, x))) ** 4;
  const e = ease(t * 1.55);
  const text = (
    x: number,
    y: number,
    s: number,
    value: string,
    fill = paper,
    style = "",
  ) =>
    `<text x="${x}" y="${y}" fill="${fill}" font-size="${s}" ${style}>${value}</text>`;
  const mono = 'font-family="Consolas,monospace" letter-spacing="2"';
  const panel = `<rect x="225" y="105" width="830" height="510" rx="22" fill="${ink}"/>`;
  const rule = (x: number, y: number, length: number) =>
    `<path d="M${x} ${y}h${length}" stroke="${a}" stroke-width="7"/>`;
  let body = "",
    transform = "";
  switch (req.templateId) {
    case "kinetic-type":
      body =
        rule(90, 215, 1090 * e) +
        text(92, 190, 24, label, a, mono) +
        `<clipPath id="reveal"><rect x="82" y="235" width="1120" height="205"/></clipPath><g clip-path="url(#reveal)">` +
        Array.from(String(p.title))
          .slice(0, 22)
          .map((ch, i, arr) =>
            text(
              90 + (i * 1090) / arr.length,
              407 + 210 * (1 - ease(t * 2.1 - i * 0.029)),
              Math.min(183, 1460 / arr.length),
              escape(ch),
              paper,
              'font-weight="900"',
            ),
          )
          .join("") +
        "</g>";
      break;
    case "lower-third":
      body = `<g transform="translate(${-115 * (1 - e)} 0)" opacity="${e}"><rect x="76" y="465" width="674" height="172" fill="${ink}"/><rect x="76" y="465" width="11" height="172" fill="${a}"/>${text(117, 548, 64, title, paper, 'font-weight="700"')}${text(121, 598, 24, label, a, mono)}</g>`;
      break;
    case "metric-counter":
      body =
        panel +
        text(290, 203, 27, label, paper, mono) +
        text(
          278,
          465,
          196,
          (Number(p.value) * e).toFixed(1) + escape(p.suffix),
          a,
          'font-weight="700" letter-spacing="-10"',
        ) +
        rule(290, 540, 700 * e);
      break;
    case "signal-chart": {
      const values = (Array.isArray(p.values) ? p.values : [])
        .slice(0, 30)
        .map((x) => Math.max(0, Number(x) || 0));
      const step = 710 / Math.max(1, values.length);
      const points = values.map((v, i) => [
        280 + step * (i + 0.5),
        545 -
          ((265 * v) / Math.max(...values, 1)) *
            ease(t * 2 - (i * 0.55) / values.length),
      ]);
      body =
        panel +
        text(280, 196, 26, label, paper, mono) +
        points
          .map(
            ([x, y]) =>
              `<rect x="${x - step * 0.3}" y="${y}" width="${step * 0.6}" height="${545 - y}" fill="#33434E"/>`,
          )
          .join("") +
        `<polyline fill="none" stroke="${a}" stroke-width="6" points="${points.map(([x, y]) => x + "," + (y - 14)).join(" ")}"/>` +
        points
          .map(
            ([x, y]) =>
              `<circle cx="${x}" cy="${y - 14}" r="8" fill="${paper}"/>`,
          )
          .join("");
      break;
    }
    case "code-card":
      body =
        panel +
        rule(285, 181, 44) +
        text(356, 190, 27, label, paper, mono) +
        String(p.code)
          .slice(0, Math.ceil(String(p.code).length * e))
          .split("\n")
          .slice(0, 6)
          .map(
            (line, i) =>
              text(284, 289 + i * 54, 25, "0" + (i + 1), "#879AAB", mono) +
              text(
                364,
                289 + i * 54,
                27,
                escape(line),
                i === 1 ? a : paper,
                mono,
              ),
          )
          .join("");
      break;
    case "split-curtain": {
      const offset = 660 * (1 - ease(1 - Math.abs(2 * t - 1)));
      body = `<g transform="translate(-${offset} 0)"><path fill="${a}" d="M0 0h640v720H0z"/>${text(90, 365, 26, label, ink, mono)}</g><g transform="translate(${offset} 0)"><path fill="${ink}" d="M640 0h640v720H640z"/>${rule(677, 360, 450)}</g>`;
      break;
    }
    case "camera-card":
      transform = `perspective(1000px) rotateY(${-53 + 60 * e}deg) rotateX(${19 * (1 - e)}deg) scale(${0.68 + 0.32 * e})`;
      body =
        panel +
        text(290, 212, 26, label, a, mono) +
        Array.from(
          { length: 12 },
          (_, i) =>
            `<ellipse cx="${820 + i * 9}" cy="365" rx="87" ry="184" stroke="${a}" stroke-width="3" fill="none" transform="rotate(${i * 6} 820 365)"/>`,
        ).join("") +
        text(
          284,
          488,
          106,
          title,
          paper,
          'font-family="Georgia" font-style="italic"',
        );
      break;
    case "vector-badge":
      body = `<g transform="translate(640 360) scale(${0.6 + 0.4 * t}) rotate(${90 * t})"><circle r="165" fill="${a}"/><path d="M-106 0L0 -38 106 0 0 38Z" fill="${ink}"/></g>`;
      break;
    default:
      throw Error("unknown template");
  }
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1280 720" width="100%" height="100%" font-family="Segoe UI, sans-serif" style="display:block;transform:${transform || "none"}">${body}</svg>`;
}
