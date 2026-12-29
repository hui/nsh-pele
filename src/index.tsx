import { Canvas, colorScheme, cleanup, computed, effect, OffscreenCanvas, openUrl, pixelRatio, platform, Scroll, signal, split, Text, View } from "nsh";
import type { CanvasRenderingContext2D, PressEvent, ScrollRef, ViewProps, ViewRef } from "nsh";
import type { JSX } from "nsh/jsx-runtime";
import { Drawing } from "nsh-pele/native";
import { readPainting, replay, type Painting } from "./paint";
import { darkTheme, lightTheme, themeVariables, type Theme } from "./theme";

export { darkTheme, lightTheme } from "./theme";
export type { Theme } from "./theme";

/** SVG content of a named icon on a 24 by 24 grid, or nothing for an icon the app does not have. */
export type IconResolver = (name: string) => string | null | undefined;
export type MonospacePart = "members" | "attributes" | "files" | "messages";
export type PeleErrorCode = "unsupported-diagram" | "syntax" | "semantic" | "limit";

/** Pele's render options. */
export interface DiagramOptions {
  fontFamily?: string;
  fontFamilyMono?: string;
  /** The parts of diagrams that are set in the monospaced font. */
  monospace?: readonly MonospacePart[];
  fontSize?: number;
  /** The width there is for the diagram. A type that can draw itself narrower does. */
  maxWidth?: number;
  /** Whether a diagram that runs across may run down when it does not fit `maxWidth`. */
  autoDirection?: boolean;
  /** The width under which that is done. Default: 640. */
  directionBreakpoint?: number;
  padding?: number;
  /** The longest source, in characters. */
  limit?: number;
  maxEdges?: number;
  /** Schemes a link or an image may use besides a relative address. */
  linkSchemes?: readonly string[];
  imageSchemes?: readonly string[];
  links?: boolean;
  images?: boolean;
  icons?: IconResolver;
  /** Mermaid's config. */
  config?: Record<string, unknown>;
  /** The time Gantt charts treat as now. */
  now?: number | Date;
}

/** Where a link of the diagram is, in the diagram's own coordinates. */
export interface LinkRegion {
  href: string;
  x: number;
  y: number;
  width: number;
  height: number;
}

/** Why pele cannot render a text. */
export class PeleError extends Error {
  code: PeleErrorCode;
  /** The diagram type, once it is known. */
  type: string | null;
  mermaidType: string | null;
  /** Counted from 1; 0 when the error has no place in the source. */
  line: number;
  column: number;
  snippet: string;

  constructor(failure: NonNullable<Drawing["failure"]>) {
    super(failure.message);
    this.name = "PeleError";
    this.code = failure.code as PeleErrorCode;
    this.type = failure.kind ?? null;
    this.mermaidType = failure.mermaidType ?? null;
    this.line = failure.line;
    this.column = failure.column;
    this.snippet = failure.snippet;
  }
}

/** A diagram laid out and ready to draw on any 2D context. */
export interface Diagram {
  /** Pele's diagram type, such as `flowchart` or `sequence`. */
  type: string;
  /** Size in points at scale 1. */
  width: number;
  height: number;
  /** The title the source gives the diagram for assistive technology (`accTitle`). */
  title: string | undefined;
  /** Where the diagram's links are, in its own coordinates. */
  links: LinkRegion[];
  /** Draws the diagram with its top left corner at the origin, `scale` points per unit. */
  draw(cx: CanvasRenderingContext2D, theme?: Theme, scale?: number): void;
  /** The link at a point of the diagram drawn at `scale`. */
  linkAt(x: number, y: number, scale?: number): LinkRegion | undefined;
}

/** The type of the diagram in a text, or null when pele does not know it. */
export function detectType(text: string): string | null {
  return Drawing.detectType(text) ?? null;
}

/** Whether pele can render the type of diagram in a text, and the app has that type. */
export function supports(text: string): boolean {
  return Drawing.supports(text);
}

// The diagrams rendered last, by source and options, the most recent at the end.
const KEPT_DIAGRAMS = 32;
const kept = new Map<string, Diagram>();

/** Forgets measured text widths and finished layouts. Call it after registering a font that diagrams already used. */
export function forgetTextWidths(): void {
  Drawing.forgetTextWidths();
  kept.clear();
}

// A canvas that is never drawn. The native half keeps the widths.
let context: CanvasRenderingContext2D | null | undefined;

function measureText(text: string, font: string): number {
  context ??= new OffscreenCanvas(1, 1).getContext("2d");
  if (!context) return text.length * 8;
  context.font = font;
  return context.measureText(text).width;
}

const zoneOffset = (utc: number): number => -60_000 * new Date(utc).getTimezoneOffset();

const DEFAULT_FONT = "system-ui";
const DEFAULT_MONO = "monospace";

// JSON has no infinity, which as a limit means none.
const finite = (limit: number | undefined): number | undefined => (limit === Infinity ? Number.MAX_SAFE_INTEGER : limit);

/**
 * Parses and lays out Mermaid text. Throws a `PeleError` for text pele cannot render.
 * Synchronous: identical text, options and fonts give an identical diagram, and the last 32 are
 * kept, so that asking for one again returns the same object at once.
 */
export function renderDiagram(source: string, options: DiagramOptions = {}): Diagram {
  const { icons, now } = options;
  const given = {
    ...options,
    fontFamily: options.fontFamily ?? DEFAULT_FONT,
    fontFamilyMono: options.fontFamilyMono ?? DEFAULT_MONO,
    limit: finite(options.limit),
    maxEdges: finite(options.maxEdges),
    now: now === undefined ? undefined : +now,
  };
  const written = JSON.stringify(given);
  const key = `${written}\0${source}`;
  // A resolver may have an icon now that it did not have before.
  const known = icons ? undefined : kept.get(key);
  if (known) {
    kept.delete(key);
    kept.set(key, known);
    return known;
  }
  const drawing = new Drawing(source, written, measureText, zoneOffset, icons && ((name) => icons(name) ?? null));
  const { summary } = drawing;
  if (summary === null) throw new PeleError(drawing.failure!);
  const [type, width, height, linked, title] = summary.split("\0");
  let regions: LinkRegion[] | undefined;
  const links = () => (regions ??= linked ? drawing.links() : []);
  // Views that share a kept diagram may differ in theme.
  const paintings = new WeakMap<Theme, Painting>();
  const diagram: Diagram = {
    type,
    width: +width,
    height: +height,
    title,
    get links() {
      return links();
    },
    draw(cx, theme = lightTheme, scale = 1) {
      let painting = paintings.get(theme);
      if (!painting) paintings.set(theme, (painting = readPainting(drawing.paint(themeVariables(theme)))));
      replay(cx, painting, scale);
    },
    // A link inside another is listed before it.
    linkAt: (x, y, scale = 1) =>
      links().find((link) => {
        const dx = x / scale - link.x;
        const dy = y / scale - link.y;
        return dx >= 0 && dy >= 0 && dx <= link.width && dy <= link.height;
      }),
  };
  // A Gantt chart also depends on the time and the time zone.
  if (!icons && type !== "gantt") {
    kept.set(key, diagram);
    if (kept.size > KEPT_DIAGRAMS) kept.delete(kept.keys().next().value!);
  }
  return diagram;
}

// ---------------------------------------------------------------------------------------------
// Component

export interface MermaidProps extends Omit<ViewProps, "children"> {
  /** Mermaid text. */
  source: string;
  /** Colors. `"auto"` (the default) follows the system's light or dark appearance. */
  theme?: Theme | "light" | "dark" | "auto";
  /** Pele's render options: fonts, font size, padding, limits, icons, Mermaid config. */
  options?: DiagramOptions;
  /**
   * Lays the diagram out for the width the view has, as pele's `mount()` does, and scales it
   * down when it is still wider. On by default; off draws it at its natural size.
   */
  fit?: boolean;
  /**
   * Lets the reader enlarge the diagram and move it about inside the view: by pinching, by the
   * wheel with Ctrl held, and by a double press. A number is the largest scale, as a multiple of
   * the diagram's natural size; `true` is 3. Off by default. Needs `fit`.
   */
  zoom?: boolean | number;
  /** Called when a link of the diagram is pressed. Without it, the link opens outside the app. */
  onLink?: (link: LinkRegion) => void;
  /** Called with each diagram once it is laid out. */
  onRender?: (diagram: Diagram) => void;
  /** Called when the text cannot be rendered. */
  onError?: (error: unknown) => void;
  /** What shows in place of a diagram that cannot be rendered. Default: the error's message. */
  fallback?: (error: unknown) => JSX.Element;
}

const errorMessage = (error: unknown): string => (error instanceof Error ? error.message : String(error));

/** Draws Mermaid text as a native canvas. */
export function Mermaid(all: MermaidProps) {
  const [props, rest] = split(all, ["source", "theme", "options", "fit", "zoom", "onLink", "onRender", "onError", "fallback"]);
  // Not known until the first layout, which nsh reports for a view without a size as well.
  const available = signal<number | undefined>(undefined);
  // The width to fit into, or 0 for the diagram's natural size.
  const room = (): number => (props.fit !== false ? (available() ?? 0) : 0);

  const theme = (): Theme => {
    const given = props.theme ?? "auto";
    if (typeof given !== "string") return given;
    return (given === "auto" ? colorScheme() : given) === "dark" ? darkTheme : lightTheme;
  };

  const state = computed<{ diagram?: Diagram; error?: unknown }>(() => {
    // Laying the diagram out before its width is known would be work to do again.
    if (props.fit !== false && available() === undefined) return {};
    const width = room();
    try {
      const diagram = renderDiagram(props.source, width > 0 ? { maxWidth: width, ...props.options } : props.options);
      props.onRender?.(diagram);
      return { diagram };
    } catch (error) {
      props.onError?.(error);
      return { error };
    }
  });

  // A diagram wider than the view is scaled down to it.
  const scale = (diagram: Diagram): number => {
    const width = room();
    return width > 0 && diagram.width > width ? width / diagram.width : 1;
  };

  // The largest zoom of the scroll view, whose 1 is the diagram at rest.
  const maxZoom = (diagram: Diagram): number => {
    const most = typeof props.zoom === "number" ? props.zoom : 3;
    return Math.max(1, most / scale(diagram));
  };
  const zooms = (): boolean => !!props.zoom && props.fit !== false;

  let scroll: ScrollRef | undefined;
  let content: ViewRef | undefined;
  let zoomed = 1;

  // nsh's Linux host draws a canvas for the screen's resolution and stretches that when a scroll
  // view zooms it, where iOS and the web draw it again. So on Linux the canvas is laid out larger
  // once a zoom rests, and a transform brings it back to its size. This is the zoom it rests at.
  const enlarged = signal(1);
  // Where the diagram starts in the zoomed content.
  const left = signal(0);
  let resting: ReturnType<typeof setTimeout> | undefined;
  const followZoom = (scale: number): void => {
    if (scale === zoomed) return;
    zoomed = scale;
    if (platform.os !== "linux") return;
    clearTimeout(resting);
    resting = setTimeout(() => enlarged.set(Math.max(1, zoomed)), 120);
  };
  cleanup(() => clearTimeout(resting));
  // How many times larger. As on iOS, no side of the bitmap passes 4096 pixels. The host draws the
  // bitmap in tiles of 256 pixels, and the background shows between two tiles that meet inside a
  // pixel of the screen. So a tile takes a whole number of those,
  const detail = (diagram: Diagram): number => {
    const side = Math.max(diagram.width, diagram.height) * scale(diagram) * pixelRatio();
    const most = Math.max(1, 4096 / side);
    return enlarged() <= most ? enlarged() : (enlarged() * 256) / Math.ceil((enlarged() * 256) / most);
  };
  // and the first one starts on a whole pixel.
  const nudge = (): number => {
    const pixels = enlarged() * pixelRatio();
    return Math.round(left() * pixels) / pixels - left();
  };

  // A new diagram starts at rest.
  effect(() => {
    if (!state().diagram || !zooms()) return;
    followZoom(1);
    scroll?.zoomTo({ scale: 1, animated: false });
    scroll?.scrollTo({ x: 0, y: 0, animated: false });
  });

  const pressLink = (diagram: Diagram, x: number, y: number): boolean => {
    const link = diagram.linkAt(x, y, scale(diagram));
    if (!link) return false;
    if (props.onLink) props.onLink(link);
    else void openUrl(link.href).catch(() => {});
    return true;
  };

  // A press on the zoomed content, which is as wide as the view with the diagram in its middle.
  // `position` is in zoomed points on the web, so the place comes from the page position.
  const pressContent = async (diagram: Diagram, { pagePosition, clickCount }: PressEvent): Promise<void> => {
    const zoom = zoomed;
    const origin = (await content?.measure())?.pagePosition;
    if (!origin) return;
    const x = (pagePosition.x - origin.x) / zoom;
    const y = (pagePosition.y - origin.y) / zoom;
    const left = (room() - diagram.width * scale(diagram)) / 2;
    if (pressLink(diagram, x - left, y) || clickCount !== 2) return;
    if (zoom > 1.01) scroll?.zoomTo({ scale: 1 });
    // Natural size, or twice the size at rest when that is larger.
    else scroll?.zoomTo({ scale: Math.max(2, 1 / scale(diagram)), x, y });
  };

  const drawing = (diagram: () => Diagram, detail: () => number = () => 1) => (
    <Canvas
      role="image"
      accessibilityLabel={diagram().title ?? `${diagram().type} diagram`}
      style={{
        width: diagram().width * scale(diagram()) * detail(),
        height: diagram().height * scale(diagram()) * detail(),
        transform: enlarged() === 1 ? undefined : [{ translateX: nudge() }, { scale: 1 / detail() }],
        transformOrigin: "0 0",
      }}
      onPress={diagram().links.length > 0 && !zooms() ? (e) => pressLink(diagram(), e.position.x, e.position.y) : undefined}
      draw={(cx) => diagram().draw(cx, theme(), scale(diagram()) * detail())}
    />
  );

  return (
    <View {...rest}>
      {/* As wide as the room inside the view's padding and border, which its own layout does not tell. */}
      <View style={{ alignSelf: "stretch" }} onLayout={(e) => available.set(e.bounds.size.width)} />
      <If
        when={state().diagram}
        else={
          <If when={state().error !== undefined}>
            {() => (props.fallback ? props.fallback(state().error) : <Text style={{ color: theme().critical, fontSize: 13, fontFamily: props.options?.fontFamilyMono ?? DEFAULT_MONO }}>{errorMessage(state().error)}</Text>)}
          </If>
        }
      >
        {(diagram) => (
          <If when={zooms()} else={drawing(diagram)}>
            <Scroll
              ref={scroll}
              maximumZoomScale={maxZoom(diagram())}
              onScroll={(e) => followZoom(e.zoomScale)}
              style={{ alignSelf: "stretch", flexGrow: 1, flexShrink: 1 }}
              contentStyle={{ flexGrow: 1 }}
            >
              <View ref={content} style={{ flexGrow: 1, alignItems: "center" }} onPress={(e) => void pressContent(diagram(), e)}>
                <View
                  style={{ width: diagram().width * scale(diagram()), height: diagram().height * scale(diagram()), overflow: "hidden" }}
                  onLayout={(e) => left.set(e.bounds.origin.x)}
                >
                  {drawing(diagram, () => detail(diagram()))}
                </View>
              </View>
            </Scroll>
          </If>
        )}
      </If>
    </View>
  );
}
