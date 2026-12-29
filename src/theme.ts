/** The colors, weights and corner radius a diagram is drawn with. Pele's `--pele-*` variables. */
export interface Theme {
  /** Backgrounds of shapes that sit on the page, and halos behind labels. Match the view behind the diagram. */
  bg: string;
  /** Text. */
  fg: string;
  /** Text on light fills set in the diagram's source. */
  fgOnLight: string;
  /** Text on dark fills set in the diagram's source. */
  fgOnDark: string;
  /** Secondary text. */
  muted: string;
  /** Edges and arrowheads. */
  line: string;
  /** Node fill. */
  surface: string;
  /** Subgraph fill. */
  surfaceAlt: string;
  /** Node and subgraph borders. */
  border: string;
  /** Highlights. */
  accent: string;
  /** Critical tasks in a Gantt chart, high priorities in a kanban. */
  critical: string;
  /** Chart and category colors. They repeat after the eighth. */
  series: readonly string[];
  /** Corner radius of rounded shapes, in points. */
  radius: number;
  /** Weight of the diagram title. */
  titleWeight: string | number;
  /** Weight of headings inside a diagram, such as class names. */
  headingWeight: string | number;
  /** Weight of bold text in labels. */
  boldWeight: string | number;
}

const SERIES = ["#4c78a8", "#f58518", "#54a24b", "#e45756", "#72b7b2", "#eeca3b", "#b279a2", "#9d755d"];

/** Pele's default colors. */
export const lightTheme: Theme = {
  bg: "#ffffff",
  fg: "#1f1f1f",
  fgOnLight: "#1f1f1f",
  fgOnDark: "#ffffff",
  muted: "#6e6e6e",
  line: "#1f1f1f",
  surface: "#f3f3f3",
  surfaceAlt: "#e6e6e6",
  border: "#8a8a8a",
  accent: "#5b7bd5",
  critical: "#e45756",
  series: SERIES,
  radius: 4,
  titleWeight: "bold",
  headingWeight: "bold",
  boldWeight: "bold",
};

export const darkTheme: Theme = {
  ...lightTheme,
  bg: "#161616",
  fg: "#e4e4e4",
  muted: "#9b9b9b",
  line: "#e4e4e4",
  surface: "#262626",
  surfaceAlt: "#333333",
  border: "#6a6a6a",
  accent: "#7c9bea",
  critical: "#ef6b6a",
};

const written = new WeakMap<Theme, string>();

/** The theme as the CSS custom properties pele's output refers to: names and values, each with a NUL after it. */
export function themeVariables(theme: Theme): string {
  let text = written.get(theme);
  if (text === undefined) {
    text =
      `--pele-bg\0${theme.bg}\0--pele-fg\0${theme.fg}\0--pele-fg-on-light\0${theme.fgOnLight}\0--pele-fg-on-dark\0${theme.fgOnDark}\0` +
      `--pele-muted\0${theme.muted}\0--pele-line\0${theme.line}\0--pele-surface\0${theme.surface}\0--pele-surface-alt\0${theme.surfaceAlt}\0` +
      `--pele-border\0${theme.border}\0--pele-accent\0${theme.accent}\0--pele-critical\0${theme.critical}\0--pele-radius\0${theme.radius}px\0` +
      `--pele-title-weight\0${theme.titleWeight}\0--pele-heading-weight\0${theme.headingWeight}\0--pele-bold-weight\0${theme.boldWeight}\0`;
    theme.series.slice(0, 8).forEach((color, i) => (text += `--pele-series-${i + 1}\0${color}\0`));
    written.set(theme, text);
  }
  return text;
}
