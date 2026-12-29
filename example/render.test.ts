import type { CanvasRenderingContext2D } from "nsh";
import { expect, test } from "nsh/test";
import { darkTheme, forgetTextWidths, lightTheme, PeleError, renderDiagram } from "nsh-pele";
import { examples } from "./examples";

// A context that keeps the paints and fonts a drawing sets and ignores the rest.
function recorder() {
  const set: Record<string, string[]> = { fillStyle: [], strokeStyle: [], font: [] };
  const texts: string[] = [];
  const cx = new Proxy({} as Record<string, unknown>, {
    get: (_, name: string) => (name === "fillText" ? (text: string) => texts.push(text) : () => {}),
    set: (_, name: string, value) => {
      set[name]?.push(String(value));
      return true;
    },
  });
  return { cx: cx as unknown as CanvasRenderingContext2D, set, texts };
}

test("draws every example with resolved colors", () => {
  for (const example of examples) {
    const diagram = renderDiagram(example.source);
    expect(diagram.width).toBeGreaterThan(0);
    expect(diagram.height).toBeGreaterThan(0);
    const { cx, set, texts } = recorder();
    diagram.draw(cx);
    expect(texts.length).toBeGreaterThan(0);
    for (const paint of [...set.fillStyle, ...set.strokeStyle, ...set.font]) {
      expect(paint).not.toContain("var(");
      expect(paint).not.toContain("color-mix(");
    }
  }
});

test("draws with the theme it is given", () => {
  const diagram = renderDiagram("flowchart LR\n  A[One] --> B[Two]");
  const light = recorder();
  diagram.draw(light.cx, lightTheme);
  expect(light.set.fillStyle).toContain(lightTheme.surface);
  expect(light.set.strokeStyle).toContain(lightTheme.border);
  expect(light.texts).toEqual(["One", "Two"]);

  const dark = recorder();
  diagram.draw(dark.cx, { ...darkTheme, surface: "#012345" });
  expect(dark.set.fillStyle).toContain("#012345");
  expect(dark.set.fillStyle).not.toContain(lightTheme.surface);
});

test("keeps the colors a diagram sets itself and mixes the colors it derives", () => {
  const styled = renderDiagram("flowchart LR\n  A[One]\n  style A fill:#abcdef,stroke:#123456");
  const first = recorder();
  styled.draw(first.cx);
  expect(first.set.fillStyle).toContain("#abcdef");
  expect(first.set.strokeStyle).toContain("#123456");

  // The halo behind a subgraph title that an edge passes is half its fill over the background.
  const crossed = renderDiagram("flowchart TD\n  X --> A\n  subgraph Title here\n    A --> B\n  end");
  const second = recorder();
  crossed.draw(second.cx, { ...lightTheme, surfaceAlt: "#000000", bg: "#ffffff" });
  expect(second.set.strokeStyle).toContain("rgba(128,128,128,1)");
});

test("finds the link at a point", () => {
  const diagram = renderDiagram('flowchart LR\n  A[One] --> B[Two]\n  click B "https://example.com/two"');
  expect(diagram.links.length).toBe(1);
  const link = diagram.links[0];
  expect(link.href).toBe("https://example.com/two");
  // B is the right-hand node.
  expect(link.x).toBeGreaterThan(diagram.width / 2);
  const x = link.x + link.width / 2;
  const y = link.y + link.height / 2;
  expect(diagram.linkAt(x, y)?.href).toBe("https://example.com/two");
  expect(diagram.linkAt(x * 2, y * 2, 2)?.href).toBe("https://example.com/two");
  expect(diagram.linkAt(link.x - 10, y)).toBeUndefined();
  expect(diagram.linkAt(x * 2, y * 2)).toBeUndefined();
});

test("lays a diagram out narrower for the width it is given", () => {
  const source = examples.find((example) => example.name === "Sequence")!.source;
  const natural = renderDiagram(source);
  const narrow = renderDiagram(source, { maxWidth: natural.width * 0.7 });
  expect(narrow.width).toBeLessThan(natural.width);
});

test("throws a PeleError for text it cannot parse", () => {
  let error: unknown;
  try {
    renderDiagram("flowchart LR\n  A -->");
  } catch (e) {
    error = e;
  }
  expect(error instanceof PeleError).toBe(true);
  expect((error as PeleError).line).toBe(2);
});

test("keeps a finished diagram until something it depends on may have changed", () => {
  const source = "flowchart LR\n  A[One] --> B[Two]";
  const first = renderDiagram(source, { fontSize: 14 });
  expect(renderDiagram(source, { fontSize: 14 }) === first).toBe(true);
  expect(renderDiagram(source, { fontSize: 20 }).height).toBeGreaterThan(first.height);
  for (let i = 0; i < 40; i++) renderDiagram(`flowchart LR\n  A${i} --> B`);
  expect(renderDiagram(source, { fontSize: 14 }) === first).toBe(false);

  const second = renderDiagram(source);
  forgetTextWidths();
  expect(renderDiagram(source) === second).toBe(false);

  // Icons may load late, and a Gantt chart marks today.
  const icon = "flowchart LR\n  A[fa:fa-car Go]";
  let loaded = false;
  const icons = () => (loaded ? '<path d="M0 0L24 24"/>' : null);
  const without = renderDiagram(icon, { icons });
  loaded = true;
  expect(renderDiagram(icon, { icons }) === without).toBe(false);
  const gantt = "gantt\n  dateFormat YYYY-MM-DD\n  A :a, 2026-01-01, 3d";
  expect(renderDiagram(gantt) === renderDiagram(gantt)).toBe(false);
});
